//! Sign-in with an email code (owner, 2026-12-27: "I don't want to continue dealing with the
//! access token because I always have to ask you for it. Let's integrate Clerk for the time being").
//!
//! The server talks to Clerk's Frontend API itself (its native-app flow: the client token travels
//! in the `Authorization` header), and the clients only ever call `/api/auth/*`. So the web app,
//! the desktop app and the phone share one small form with no Clerk SDK: the site's strict
//! Content-Security-Policy stays as it is and the phone needs no new build. It is also the seam
//! our own sign-in service replaces later: only this file knows about Clerk.
//!
//! Who may sign in is decided in Clerk: its sign-ups are restricted, so only an account the owner
//! added there exists. A verified code is exchanged for a session of our own (a random token, only
//! its SHA-256 on disk), accepted wherever the access token is. After that Clerk is not involved:
//! it being down never cuts off a signed-in screen. `STOCKWATCHER_API_TOKEN` keeps working, for
//! the MCP server, the archiver and as the way in when email is not.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::AppState;

/// Our session tokens start with this, so the access token is never looked up as one.
const PREFIX: &str = "sws_";
const FILE: &str = "sessions.json";
/// A session unused this long is over. Every use moves it on, so a screen in use stays signed in.
const IDLE_MS: u64 = 90 * 86_400_000;
/// `last_used` is written at most this often per session.
const TOUCH_MS: u64 = 86_400_000;
/// Clerk's codes last 10 minutes.
const FLOW_TTL: Duration = Duration::from_secs(600);
/// Wrong codes allowed per emailed code.
const MAX_TRIES: u8 = 5;
/// Codes asked for, by anyone, per window: each one is an email.
const MAX_STARTS: usize = 6;
const MAX_SESSIONS: usize = 50;

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    /// SHA-256 of the token, hex. The token itself is only ever on the device.
    hash: String,
    /// The Clerk user id.
    user: String,
    created_ms: u64,
    last_used_ms: u64,
}

struct Flow {
    at: Instant,
    tries: u8,
    /// The Clerk sign-in, or None for an address that has no access: it asks for a code all the
    /// same and none is ever right, so the form does not tell strangers which address works.
    clerk: Option<ClerkFlow>,
}

#[derive(Clone)]
struct ClerkFlow {
    id: String,
    /// Clerk's client token for this attempt.
    client: String,
}

struct Inner {
    /// Clerk's Frontend API, e.g. `https://<name>.clerk.accounts.dev`. None = not configured:
    /// only the access token signs in.
    base: Option<String>,
    http: Option<reqwest::Client>,
    dir: Option<PathBuf>,
    sessions: Mutex<Vec<Session>>,
    flows: Mutex<HashMap<String, Flow>>,
    starts: Mutex<VecDeque<Instant>>,
}

#[derive(Clone)]
pub struct SignIn(Arc<Inner>);

/// What a caller is told; the details go to the log.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    NotConfigured,
    BadRequest,
    TooMany,
    /// The code is wrong, or its time or tries are up.
    WrongCode {
        restart: bool,
    },
    Unavailable,
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Failure::NotConfigured => (StatusCode::NOT_FOUND, "not_configured"),
            Failure::BadRequest => (StatusCode::BAD_REQUEST, "bad_request"),
            Failure::TooMany => (StatusCode::TOO_MANY_REQUESTS, "too_many"),
            Failure::WrongCode { restart: false } => {
                (StatusCode::UNPROCESSABLE_ENTITY, "wrong_code")
            }
            Failure::WrongCode { restart: true } => (StatusCode::GONE, "code_expired"),
            Failure::Unavailable => (StatusCode::BAD_GATEWAY, "unavailable"),
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// 32 random bytes, hex.
fn random() -> Result<String, Failure> {
    let mut b = [0u8; 32];
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut b)
        .map_err(|_| Failure::Unavailable)?;
    Ok(hex(&b))
}

/// `application/x-www-form-urlencoded`, which is what the Frontend API takes.
fn form(fields: &[(&str, &str)]) -> String {
    let enc = |s: &str| {
        s.bytes().fold(String::new(), |mut o, b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                o.push(b as char);
            } else {
                o.push_str(&format!("%{b:02X}"));
            }
            o
        })
    };
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Clerk's development instances accept a fixed, public code for `+clerk_test` addresses. Such an
/// address never signs in here, whatever accounts exist; a debug build may allow it for testing.
fn is_test_address(email: &str) -> bool {
    email.contains("+clerk_test")
        && !(cfg!(debug_assertions) && std::env::var("CLERK_TEST_EMAILS").is_ok_and(|v| v == "1"))
}

struct Reply {
    status: u16,
    client: Option<String>,
    body: Value,
}

impl SignIn {
    /// `base` as configured (`CLERK_FRONTEND_API`), `dir` where the sessions are kept (None = in
    /// memory, tests). An unreadable session file is set aside and logged: everyone signs in again.
    pub fn new(base: Option<String>, dir: Option<PathBuf>) -> Self {
        let http = base.as_ref().and_then(|_| {
            crate::alerts::push::https_client(Duration::from_secs(15))
                .inspect_err(|e| tracing::error!(error = %e, "sign-in: no HTTPS client"))
                .ok()
        });
        let sessions = dir.as_deref().map(load).unwrap_or_default();
        Self(Arc::new(Inner {
            base: base.map(|b| b.trim_end_matches('/').to_owned()),
            http,
            dir,
            sessions: Mutex::new(sessions),
            flows: Mutex::default(),
            starts: Mutex::default(),
        }))
    }

    pub fn off() -> Self {
        Self::new(None, None)
    }

    pub fn enabled(&self) -> bool {
        self.0.base.is_some() && self.0.http.is_some()
    }

    /// Whether `token` is a live session of ours. Moves its last use on.
    pub fn accepts(&self, token: &str) -> bool {
        if !token.starts_with(PREFIX) {
            return false;
        }
        let (h, now) = (hash(token), now_ms());
        let mut all = lock(&self.0.sessions);
        let Some(s) = all.iter_mut().find(|s| s.hash == h) else {
            return false;
        };
        if now.saturating_sub(s.last_used_ms) > IDLE_MS {
            return false;
        }
        if now.saturating_sub(s.last_used_ms) > TOUCH_MS {
            s.last_used_ms = now;
            self.save(&mut all);
        }
        true
    }

    pub fn revoke(&self, token: &str) {
        let h = hash(token);
        let mut all = lock(&self.0.sessions);
        let before = all.len();
        all.retain(|s| s.hash != h);
        if all.len() != before {
            self.save(&mut all);
        }
    }

    /// Drops what has expired and writes the rest. A few hundred bytes, on a sign-in or once a
    /// day per device, so it is written in place rather than from a task of its own.
    fn save(&self, all: &mut Vec<Session>) {
        let now = now_ms();
        all.retain(|s| now.saturating_sub(s.last_used_ms) <= IDLE_MS);
        let Some(dir) = &self.0.dir else { return };
        let bytes = serde_json::to_vec_pretty(all).expect("json");
        if let Err(e) = std::fs::create_dir_all(dir)
            .and_then(|()| crate::settings::write_atomic(dir, FILE, &bytes))
        {
            tracing::error!(error = %e, "sign-in: could not save the sessions");
        }
    }

    async fn clerk(
        &self,
        path: &str,
        client: Option<&str>,
        fields: &[(&str, &str)],
    ) -> Result<Reply, Failure> {
        let (Some(base), Some(http)) = (&self.0.base, &self.0.http) else {
            return Err(Failure::NotConfigured);
        };
        let mut req = http
            .post(format!("{base}/v1/client/sign_ins{path}?_is_native=1"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form(fields));
        if let Some(c) = client {
            req = req.header("authorization", c);
        }
        let failed = |e: reqwest::Error| {
            tracing::warn!(error = %e.without_url(), "sign-in: Clerk did not answer");
            Failure::Unavailable
        };
        let res = req.send().await.map_err(failed)?;
        let status = res.status().as_u16();
        let client = res
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = res.bytes().await.map_err(failed)?;
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status == 429 {
            return Err(Failure::TooMany);
        }
        if status >= 500 {
            tracing::warn!(status, "sign-in: Clerk failed");
            return Err(Failure::Unavailable);
        }
        Ok(Reply {
            status,
            client,
            body,
        })
    }

    /// Emails a code to `email` and returns the attempt's id, for [`SignIn::verify`].
    pub async fn start(&self, email: &str) -> Result<String, Failure> {
        if !self.enabled() {
            return Err(Failure::NotConfigured);
        }
        let email = email.trim().to_lowercase();
        if email.len() > 254 || !email.contains('@') || email.contains(char::is_whitespace) {
            return Err(Failure::BadRequest);
        }
        {
            let mut starts = lock(&self.0.starts);
            while starts.front().is_some_and(|t| t.elapsed() > FLOW_TTL) {
                starts.pop_front();
            }
            if starts.len() >= MAX_STARTS {
                return Err(Failure::TooMany);
            }
            starts.push_back(Instant::now());
        }
        let clerk = if is_test_address(&email) {
            None
        } else {
            self.send_code(&email).await?
        };
        let id = random()?;
        let mut flows = lock(&self.0.flows);
        flows.retain(|_, f| f.at.elapsed() < FLOW_TTL);
        flows.insert(
            id.clone(),
            Flow {
                at: Instant::now(),
                tries: 0,
                clerk,
            },
        );
        Ok(id)
    }

    /// None when Clerk has no such account.
    async fn send_code(&self, email: &str) -> Result<Option<ClerkFlow>, Failure> {
        let r = self.clerk("", None, &[("identifier", email)]).await?;
        if r.status != 200 {
            let code = r.body["errors"][0]["code"].as_str().unwrap_or("?");
            tracing::info!(status = r.status, code, "sign-in: refused");
            return Ok(None);
        }
        let res = &r.body["response"];
        let factor = res["supported_first_factors"]
            .as_array()
            .and_then(|f| f.iter().find(|f| f["strategy"] == "email_code"))
            .and_then(|f| f["email_address_id"].as_str());
        let (Some(id), Some(address), Some(client)) = (res["id"].as_str(), factor, r.client) else {
            tracing::warn!("sign-in: Clerk offers no email code for this account");
            return Err(Failure::Unavailable);
        };
        let sent = self
            .clerk(
                &format!("/{id}/prepare_first_factor"),
                Some(&client),
                &[("strategy", "email_code"), ("email_address_id", address)],
            )
            .await?;
        if sent.status != 200 {
            tracing::warn!(status = sent.status, "sign-in: the code was not sent");
            return Err(Failure::Unavailable);
        }
        Ok(Some(ClerkFlow {
            id: id.to_owned(),
            client: sent.client.unwrap_or(client),
        }))
    }

    /// The emailed code, for a session token of ours.
    pub async fn verify(&self, flow: &str, code: &str) -> Result<String, Failure> {
        let code = code.trim();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Failure::BadRequest);
        }
        let (clerk, left) = {
            let mut flows = lock(&self.0.flows);
            flows.retain(|_, f| f.at.elapsed() < FLOW_TTL && f.tries < MAX_TRIES);
            let Some(f) = flows.get_mut(flow) else {
                return Err(Failure::WrongCode { restart: true });
            };
            // Counted before asking, so parallel guesses cannot share one try.
            f.tries += 1;
            (f.clerk.clone(), MAX_TRIES - f.tries)
        };
        let wrong = Failure::WrongCode { restart: left == 0 };
        let Some(clerk) = clerk else {
            return Err(wrong);
        };
        let r = self
            .clerk(
                &format!("/{}/attempt_first_factor", clerk.id),
                Some(&clerk.client),
                &[("strategy", "email_code"), ("code", code)],
            )
            .await?;
        if r.status != 200 {
            return Err(wrong);
        }
        let res = &r.body["response"];
        let session = res["created_session_id"].as_str();
        // The user of the session this attempt created, from Clerk's own answer over TLS.
        let user = session.and_then(|id| {
            r.body["client"]["sessions"]
                .as_array()?
                .iter()
                .find(|s| s["id"] == id)?["user"]["id"]
                .as_str()
        });
        let (Some("complete"), Some(user)) = (res["status"].as_str(), user) else {
            tracing::warn!(status = %res["status"], "sign-in: the account needs another step");
            return Err(Failure::Unavailable);
        };
        lock(&self.0.flows).remove(flow);
        let token = format!("{PREFIX}{}", random()?);
        let now = now_ms();
        let mut all = lock(&self.0.sessions);
        if all.len() >= MAX_SESSIONS {
            // The least recently used device makes room.
            all.sort_by_key(|s| std::cmp::Reverse(s.last_used_ms));
            all.truncate(MAX_SESSIONS - 1);
        }
        all.push(Session {
            hash: hash(&token),
            user: user.to_owned(),
            created_ms: now,
            last_used_ms: now,
        });
        self.save(&mut all);
        tracing::info!(user, "signed in");
        Ok(token)
    }
}

fn load(dir: &std::path::Path) -> Vec<Session> {
    let path = dir.join(FILE);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            tracing::error!(error = %e, "sign-in: could not read the sessions");
            return Vec::new();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        tracing::error!(error = %e, "sign-in: the session file is unreadable, set aside");
        let _ = std::fs::rename(&path, dir.join(format!("{FILE}.corrupt")));
        Vec::new()
    })
}

#[derive(Deserialize)]
pub struct StartBody {
    email: String,
}

#[derive(Deserialize)]
pub struct VerifyBody {
    flow: String,
    code: String,
}

/// `GET /api/auth`: how this server lets people in, so the form shows only what works.
pub async fn methods(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "email": state.sign_in().enabled() }))
}

/// `POST /api/auth/start {email}` → `{flow}`. The same answer whether or not the address has access.
pub async fn start(
    State(state): State<AppState>,
    Json(b): Json<StartBody>,
) -> Result<Json<Value>, Failure> {
    let flow = state.sign_in().start(&b.email).await?;
    Ok(Json(json!({ "flow": flow })))
}

/// `POST /api/auth/verify {flow, code}` → `{token}`, used exactly like the access token.
pub async fn verify(
    State(state): State<AppState>,
    Json(b): Json<VerifyBody>,
) -> Result<Json<Value>, Failure> {
    let token = state.sign_in().verify(&b.flow, &b.code).await?;
    Ok(Json(json!({ "token": token })))
}

/// `POST /api/auth/sign-out`: ends the bearer session. The access token is not ours to end.
pub async fn sign_out(State(state): State<AppState>, headers: HeaderMap) -> StatusCode {
    if let Some(t) = crate::auth::bearer(&headers) {
        state.sign_in().revoke(t);
    }
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::Path;
    use axum::routing::post;

    /// Clerk's Frontend API as probed on 2026-12-27: one account, the code 123456.
    async fn fake_clerk() -> String {
        async fn create(body: String) -> Response {
            if !body.contains("identifier=me%40example.com") {
                let e = json!({ "errors": [{ "code": "form_identifier_not_found" }] });
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(e)).into_response();
            }
            let r = json!({ "response": { "id": "sia_1", "status": "needs_first_factor",
                "supported_first_factors": [{ "strategy": "email_code", "email_address_id": "idn_1" }] } });
            ([("authorization", "client-jwt")], Json(r)).into_response()
        }
        async fn step(
            Path((id, step)): Path<(String, String)>,
            h: HeaderMap,
            body: String,
        ) -> Response {
            assert_eq!(id, "sia_1");
            assert_eq!(h["authorization"], "client-jwt");
            if step == "prepare_first_factor" {
                assert!(body.contains("email_address_id=idn_1"));
                return Json(json!({ "response": { "status": "needs_first_factor" } }))
                    .into_response();
            }
            if !body.contains("code=123456") {
                let e = json!({ "errors": [{ "code": "form_code_incorrect" }] });
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(e)).into_response();
            }
            Json(
                json!({ "response": { "status": "complete", "created_session_id": "sess_1" },
                "client": { "sessions": [{ "id": "sess_1", "user": { "id": "user_1" } }] } }),
            )
            .into_response()
        }
        let app = Router::new()
            .route("/v1/client/sign_ins", post(create))
            .route("/v1/client/sign_ins/{id}/{step}", post(step));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn a_code_becomes_a_session_that_survives_a_restart_until_signed_out() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_clerk().await;
        let open = || SignIn::new(Some(base.clone()), Some(dir.path().join("auth")));
        let s = open();
        let flow = s.start(" Me@Example.com ").await.unwrap();
        assert_eq!(
            s.verify(&flow, "000000").await,
            Err(Failure::WrongCode { restart: false })
        );
        let token = s.verify(&flow, "123456").await.unwrap();
        assert!(s.accepts(&token));
        assert!(!s.accepts(&format!("{token}0")) && !s.accepts("sws_") && !s.accepts(""));
        // A code works once.
        assert!(s.verify(&flow, "123456").await.is_err());
        // The token itself is never on disk.
        let file = std::fs::read_to_string(dir.path().join("auth").join(FILE)).unwrap();
        assert!(!file.contains(&token) && file.contains(&hash(&token)));
        let again = open();
        assert!(again.accepts(&token));
        again.revoke(&token);
        assert!(!again.accepts(&token) && !open().accepts(&token));
    }

    #[tokio::test]
    async fn a_stranger_gets_the_same_answer_and_never_a_session() {
        let s = SignIn::new(Some(fake_clerk().await), None);
        for email in ["stranger@example.com", "me+clerk_test@example.com"] {
            let flow = s.start(email).await.unwrap();
            for i in 0..MAX_TRIES {
                assert_eq!(
                    s.verify(&flow, "123456").await,
                    Err(Failure::WrongCode {
                        restart: i + 1 == MAX_TRIES
                    })
                );
            }
        }
    }

    #[tokio::test]
    async fn guesses_and_emails_are_limited() {
        let s = SignIn::new(Some(fake_clerk().await), None);
        let flow = s.start("me@example.com").await.unwrap();
        for _ in 0..MAX_TRIES {
            assert!(s.verify(&flow, "000000").await.is_err());
        }
        // Out of tries: the right code no longer helps.
        assert_eq!(
            s.verify(&flow, "123456").await,
            Err(Failure::WrongCode { restart: true })
        );
        for _ in 1..MAX_STARTS {
            s.start("me@example.com").await.unwrap();
        }
        assert_eq!(s.start("me@example.com").await, Err(Failure::TooMany));
        assert_eq!(s.verify("x", "12a456").await, Err(Failure::BadRequest));
    }

    #[tokio::test]
    async fn an_idle_session_ends_and_a_used_one_moves_on() {
        let s = SignIn::off();
        let add = |t: &str, age: u64| {
            lock(&s.0.sessions).push(Session {
                hash: hash(t),
                user: "u".into(),
                created_ms: 0,
                last_used_ms: now_ms() - age,
            })
        };
        add("sws_old", IDLE_MS + 1_000);
        add("sws_new", IDLE_MS - 60_000);
        assert!(!s.accepts("sws_old"));
        assert!(s.accepts("sws_new"));
        assert!(now_ms() - lock(&s.0.sessions)[0].last_used_ms < 60_000);
        assert_eq!(s.start("me@example.com").await, Err(Failure::NotConfigured));
    }
}
