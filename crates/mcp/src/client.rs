//! The two ways in: HTTP `/api/*` with the bearer token, and `/ws` with the token in `hello`
//! (docs/CONVENTIONS.md "Auth"). The token is only ever put in a header or the hello frame,
//! never in a URL, an error message or a log line.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout_at};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::config::Config;
use crate::wire::{self, Mode};

fn tls_config() -> Result<rustls::ClientConfig, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("tls: {e}"))?
        .with_platform_verifier()
        .map_err(|e| format!("tls verifier: {e}"))?
        .with_no_client_auth())
}

#[derive(Clone)]
pub struct Client {
    cfg: Config,
    http: reqwest::Client,
}

impl Client {
    pub fn new(cfg: Config) -> Result<Client, String> {
        let http = reqwest::Client::builder()
            .use_preconfigured_tls(tls_config()?)
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(8))
            // The bearer header must only ever reach the configured host.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(wire::CLIENT)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Client { cfg, http })
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// `GET {base}/api{path}` as JSON. A non-2xx answer is an error carrying the status and
    /// the body's first 300 characters (the server's `{"error": ...}`).
    pub async fn get(&self, path: &str) -> Result<Value, String> {
        let url = format!("{}/api{}", self.cfg.base, path);
        let mut req = self.http.get(&url);
        if let Some(t) = &self.cfg.token {
            req = req.bearer_auth(t);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("GET /api{path}: {}", e.without_url()))?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| format!("GET /api{path}: {}", e.without_url()))?;
        if !status.is_success() {
            let head: String = body.chars().take(300).collect();
            return Err(format!("GET /api{path}: HTTP {status}: {head}"));
        }
        serde_json::from_str(&body).map_err(|e| format!("GET /api{path}: not JSON: {e}"))
    }

    /// A `/ws` connection on `mode`'s market, past the handshake.
    pub async fn connect(&self, mode: Mode) -> Result<Session, String> {
        let connector = tokio_tungstenite::Connector::Rustls(Arc::new(tls_config()?));
        let connecting = tokio_tungstenite::connect_async_tls_with_config(
            self.cfg.ws_url(),
            None,
            false,
            Some(connector),
        );
        let (ws, _) = tokio::time::timeout(Duration::from_secs(20), connecting)
            .await
            .map_err(|_| "ws connect timed out".to_string())?
            .map_err(|e| format!("ws connect: {e}"))?;
        let mut s = Session {
            ws,
            initial: Vec::new(),
        };
        s.send(&wire::hello(self.cfg.token.as_deref(), mode))
            .await?;
        s.handshake().await?;
        Ok(s)
    }
}

pub struct Session {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    /// What the server sent before any request: `welcome`, `paper.state`, `replay.clock`,
    /// `settings.snapshot`, `alerts.history` (crates/server/src/ws.rs `session`).
    pub initial: Vec<Value>,
}

impl Session {
    pub async fn send(&mut self, v: &Value) -> Result<(), String> {
        self.ws
            .send(Message::Text(v.to_string().into()))
            .await
            .map_err(|e| format!("ws send: {e}"))
    }

    /// Reads until `alerts.history`, the last frame the server sends unasked, or 6 s.
    async fn handshake(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut welcomed = false;
        while let Some(f) = self.next(deadline).await? {
            match wire::frame_type(&f) {
                "error" if !welcomed => {
                    return Err(format!(
                        "server refused the connection: {} ({})",
                        f["code"].as_str().unwrap_or("?"),
                        f["message"].as_str().unwrap_or("")
                    ));
                }
                "welcome" => welcomed = true,
                _ => {}
            }
            let done = wire::frame_type(&f) == "alerts.history";
            self.initial.push(f);
            if done {
                break;
            }
        }
        if !welcomed {
            return Err("no welcome from the server".into());
        }
        Ok(())
    }

    /// The next JSON frame before `deadline` (None = deadline passed). Answers the server's
    /// heartbeat `ping` with `pong`, so a long `watch` is never dropped as silent.
    pub async fn next(&mut self, deadline: Instant) -> Result<Option<Value>, String> {
        loop {
            let msg = match timeout_at(deadline, self.ws.next()).await {
                Err(_) => return Ok(None),
                Ok(None) => return Err("ws closed by the server".into()),
                Ok(Some(Err(e))) => return Err(format!("ws: {e}")),
                Ok(Some(Ok(m))) => m,
            };
            let text = match msg {
                Message::Text(t) => t.to_string(),
                Message::Close(c) => {
                    return Err(format!(
                        "ws closed by the server{}",
                        c.map(|c| format!(": {} {}", u16::from(c.code), c.reason))
                            .unwrap_or_default()
                    ));
                }
                _ => continue,
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if wire::frame_type(&v) == "ping" {
                let ts = v["ts"].as_u64().unwrap_or(0);
                self.send(&wire::pong(ts)).await?;
                continue;
            }
            if wire::frame_type(&v) == "pong" {
                continue;
            }
            return Ok(Some(v));
        }
    }

    pub fn initial_frame(&self, ty: &str) -> Option<&Value> {
        self.initial
            .iter()
            .rev()
            .find(|f| wire::frame_type(f) == ty)
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}
