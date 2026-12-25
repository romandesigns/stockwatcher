//! `stockwatcher-mcp`: an MCP server on stdio that observes and drives a running stockwatcher
//! server through its public API only (HTTP `/api/*`, WebSocket `/ws`), like any other client.
//! It never links or starts the server. Configuration: crate::config. Tools and levels:
//! crate::tools. Owner approval for full control: 2026-12-25.
//!
//! stdout is the MCP channel: diagnostics go to stderr only.

mod client;
mod config;
mod shrink;
mod tools;
mod wire;

use rmcp::ServiceExt;

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("stockwatcher-mcp: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cfg = config::Config::from_env()?;
    if cfg.token.is_none() {
        eprintln!("stockwatcher-mcp: no SW_TOKEN / SW_ENV_FILE: requests go out without a token");
    }
    eprintln!(
        "stockwatcher-mcp: {} at level {}, actions log {}",
        cfg.base,
        cfg.level.as_str(),
        cfg.log_path.display()
    );
    let tools = tools::Tools::new(client::Client::new(cfg)?);
    let service = tools
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| format!("mcp start: {e}"))?;
    service.waiting().await.map_err(|e| format!("mcp: {e}"))?;
    Ok(())
}
