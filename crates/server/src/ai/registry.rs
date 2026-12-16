//! The hot-swappable b-good-2 model (P2 of 00-PLAN.md): the server serves whatever model
//! `<archive>/ai/models/b-good-2/active.json` names, verified by its sha256, and falls back to the
//! frozen finalist embedded in the binary when there is no such file. A restart costs six
//! detectors their day, so a promotion must land without one.
//!
//! # How a swap lands
//!
//! A thread started with b-good ([`spawn_poller`]) reads `active.json` once a minute (and the
//! loop's `status.json`, for the panel's model line). A new or changed pointer is verified (the
//! file's sha256 equals the pointer's, the file parses, its features are b-good-2's in order) and
//! then **applied only outside the trading day's sessions** (04:00–20:00 ET on a trading date;
//! [`in_session`]) or at start, so one session is never decided by two models. The nightly loop
//! writes promotions after 20:00 ET, so a promotion is normally live within a minute and the next
//! morning's 04:00 decisions use it. A pointer that fails verification is logged once and the
//! current model stays.
//!
//! b-good-1 (the confidence tag) is not in the loop: its quote features need recorded quote days
//! the loop does not have yet (P2-P3-BRIEF.md), so it stays the embedded frozen finalist.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde_json::{Value, json};

use crate::bgood::XgbModel;

/// The served b-good-2 and why it is the one.
#[derive(Debug)]
pub struct Active {
    pub model: Arc<XgbModel>,
    /// [`crate::bgood::version`] of the model (12 hex).
    pub version: String,
    /// `frozen` (the embedded finalist) or `promoted` (a loop challenger).
    pub source: &'static str,
    /// ISO date (or time) it went live, and the one-line reason.
    pub since: String,
    pub why: String,
    /// The file's sha256 (the model text), for the pointer comparison.
    pub file_sha256: String,
    /// The owner-facing model number: the frozen finalist is v1, each automatic promotion adds
    /// one, a rollback shows the number it went back to.
    pub number: u32,
    /// The last session of the data it was trained on.
    pub trained_through: String,
    /// The number it replaced (an upgrade) and whether it came back by a rollback.
    pub from_number: Option<u32>,
    pub rolled_back: bool,
}

struct State {
    active: Arc<Active>,
    /// The loop's `status.json` (for the panel), `Null` when absent.
    loop_status: Value,
    /// Bumped on every change of either, so the panel knows to resend.
    generation: u64,
    /// The last pointer contents seen (applied or refused), so a bad pointer warns once.
    seen_pointer: Option<String>,
    pending: Option<Arc<Active>>,
}

static STATE: RwLock<Option<State>> = RwLock::new(None);

/// The frozen finalist's core ended about here (T1-REPORT.md: "Core ends about 2024-04-25").
pub const FROZEN_TRAINED_THROUGH: &str = "2024-04-25";

fn embedded() -> Arc<Active> {
    let txt = include_str!("../bgood/b-good-2.xgb.txt");
    let m = XgbModel::parse(txt).expect("b-good-2.xgb.txt");
    Arc::new(Active {
        version: crate::bgood::version(&m),
        model: Arc::new(m),
        source: "frozen",
        since: "2026-11-22".into(),
        why: "the research finalist, frozen; no challenger has beaten it yet".into(),
        file_sha256: sha256_hex(txt.as_bytes()),
        number: 1,
        trained_through: FROZEN_TRAINED_THROUGH.into(),
        from_number: None,
        rolled_back: false,
    })
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.write().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| State {
        active: embedded(),
        loop_status: Value::Null,
        generation: 0,
        seen_pointer: None,
        pending: None,
    });
    f(s)
}

/// The model b-good-2 decides with now.
pub fn active() -> Arc<Active> {
    {
        let g = STATE.read().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = g.as_ref() {
            return s.active.clone();
        }
    }
    with_state(|s| s.active.clone())
}

/// Changes whenever the model or the loop status changes.
pub fn generation() -> u64 {
    with_state(|s| s.generation)
}

/// The loop's last `status.json`.
pub fn loop_status() -> Value {
    with_state(|s| s.loop_status.clone())
}

pub fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub fn models_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("ai").join("models").join("b-good-2")
}

pub fn pointer_path(archive_root: &Path) -> PathBuf {
    models_dir(archive_root).join("active.json")
}

pub fn status_path(archive_root: &Path) -> PathBuf {
    archive_root.join("ai").join("loop").join("status.json")
}

/// Reads and verifies a pointer (`active.json`): `Ok(None)` = no pointer, the frozen model.
pub fn load_pointer(archive_root: &Path) -> Result<Option<Active>, String> {
    let p = pointer_path(archive_root);
    let txt = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    let v: Value = serde_json::from_str(&txt).map_err(|e| format!("active.json: {e}"))?;
    if v["source"] == "frozen" {
        // A rollback to the frozen finalist keeps its reason on the model line.
        if v["rolled_back"].as_bool().unwrap_or(false) {
            let e = embedded();
            return Ok(Some(Active {
                model: e.model.clone(),
                version: e.version.clone(),
                source: "frozen",
                since: v["since"].as_str().unwrap_or("").to_string(),
                why: v["why"].as_str().unwrap_or("").to_string(),
                file_sha256: e.file_sha256.clone(),
                number: 1,
                trained_through: FROZEN_TRAINED_THROUGH.into(),
                from_number: v["from_number"].as_u64().map(|n| n as u32),
                rolled_back: true,
            }));
        }
        return Ok(None);
    }
    let file = v["file"].as_str().ok_or("active.json: no file")?;
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return Err(format!("active.json: bad file name {file:?}"));
    }
    let want = v["sha256"].as_str().ok_or("active.json: no sha256")?;
    let bytes =
        std::fs::read(models_dir(archive_root).join(file)).map_err(|e| format!("{file}: {e}"))?;
    let got = sha256_hex(&bytes);
    if got != want {
        return Err(format!("{file}: sha256 {got} != pointer's {want}"));
    }
    let txt = String::from_utf8(bytes).map_err(|_| format!("{file}: not utf-8"))?;
    let m = XgbModel::parse(&txt).map_err(|e| format!("{file}: {e}"))?;
    if m.features
        .iter()
        .map(String::as_str)
        .ne(crate::bgood::logic::FEATS.iter().copied())
    {
        return Err(format!("{file}: features are not b-good-2's"));
    }
    Ok(Some(Active {
        version: crate::bgood::version(&m),
        model: Arc::new(m),
        source: "promoted",
        since: v["since"].as_str().unwrap_or("").to_string(),
        why: v["why"].as_str().unwrap_or("").to_string(),
        file_sha256: got,
        number: v["number"].as_u64().unwrap_or(2) as u32,
        trained_through: v["trained_through"].as_str().unwrap_or("").to_string(),
        from_number: v["from_number"].as_u64().map(|n| n as u32),
        rolled_back: v["rolled_back"].as_bool().unwrap_or(false),
    }))
}

/// Whether `now_ns` falls inside the trading day's sessions (04:00–20:00 ET on a trading date).
pub fn in_session(now_ns: i64) -> bool {
    use market_events::session::{sessions_for, trading_date};
    let d = trading_date(market_events::UnixNanos(now_ns));
    sessions_for(d).iter().any(|(id, s, e)| {
        id.kind != market_events::SessionKind::Overnight && s.0 <= now_ns && now_ns < e.0
    })
}

/// One poll: reads the pointer and the loop status; applies a verified change when `may_apply`.
/// Returns what happened, for the log.
pub fn poll(archive_root: &Path, may_apply: bool) -> Option<String> {
    let status = std::fs::read_to_string(status_path(archive_root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(Value::Null);
    let pointer = std::fs::read_to_string(pointer_path(archive_root)).ok();
    let mut msg = None;
    let loaded = with_state(|s| {
        if s.loop_status != status {
            s.loop_status = status;
            s.generation += 1;
        }
        if s.seen_pointer == pointer && s.pending.is_none() {
            return None;
        }
        Some(pointer.clone())
    });
    if let Some(ptr) = loaded {
        let changed = with_state(|s| s.seen_pointer != ptr);
        if changed {
            let next = match load_pointer(archive_root) {
                Ok(Some(a)) => Some(Arc::new(a)),
                Ok(None) => Some(embedded()),
                Err(e) => {
                    msg = Some(format!("pointer refused, current model kept: {e}"));
                    None
                }
            };
            with_state(|s| {
                s.seen_pointer = ptr;
                if let Some(n) = next
                    && (n.file_sha256 != s.active.file_sha256
                        || n.number != s.active.number
                        || n.since != s.active.since)
                {
                    s.pending = Some(n);
                }
            });
        }
    }
    with_state(|s| {
        if may_apply && let Some(n) = s.pending.take() {
            msg = Some(format!(
                "b-good-2 model now {} ({}, since {}): {}",
                n.version, n.source, n.since, n.why
            ));
            s.active = n;
            s.generation += 1;
        }
    });
    msg
}

/// Starts the once-a-minute poll (b-good's live market only). The first poll applies at once
/// (start: no session has been decided by this process yet).
pub fn spawn_poller(archive_root: PathBuf) {
    if let Some(m) = poll(&archive_root, true) {
        tracing::info!("ai: {m}");
    }
    let a = active();
    tracing::info!(version = %a.version, source = a.source, since = %a.since, "ai: b-good-2 model at start");
    let _ = std::thread::Builder::new()
        .name("ai-models".into())
        .spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
                if let Some(m) = poll(&archive_root, !in_session(now)) {
                    tracing::warn!("ai: {m}");
                }
            }
        });
}

/// The panel's model line.
pub fn model_json() -> Value {
    let a = active();
    json!({
        "id": crate::bgood::PICK_ID,
        "version": a.version,
        "source": a.source,
        "since": a.since,
        "why": a.why,
        "theta": a.model.theta,
        "number": a.number,
        "label": format!("v{}", a.number),
        "trained_through": a.trained_through,
        "from_number": a.from_number,
        "rolled_back": a.rolled_back,
        "tooltip": format!("AI model version: goes up by one each time it upgrades itself. Trained on data through {}.", a.trained_through),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_is_the_frozen_finalist() {
        let a = embedded();
        assert_eq!(a.version, "e4273799d70e");
        assert_eq!(a.source, "frozen");
    }

    #[test]
    fn pointer_is_verified() {
        let dir = std::env::temp_dir().join(format!("swai-reg-{}", std::process::id()));
        let md = models_dir(&dir);
        std::fs::create_dir_all(&md).unwrap();
        assert!(load_pointer(&dir).unwrap().is_none());
        let txt = include_str!("../bgood/b-good-2.xgb.txt");
        std::fs::write(md.join("x.xgb.txt"), txt).unwrap();
        std::fs::write(
            pointer_path(&dir),
            json!({"file": "x.xgb.txt", "sha256": "00", "since": "s", "why": "w"}).to_string(),
        )
        .unwrap();
        assert!(load_pointer(&dir).is_err());
        std::fs::write(
            pointer_path(&dir),
            json!({"file": "x.xgb.txt", "sha256": sha256_hex(txt.as_bytes()), "since": "s", "why": "w"}).to_string(),
        )
        .unwrap();
        let a = load_pointer(&dir).unwrap().unwrap();
        assert_eq!(a.source, "promoted");
        std::fs::write(
            pointer_path(&dir),
            json!({"file": "../x", "sha256": "00"}).to_string(),
        )
        .unwrap();
        assert!(load_pointer(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
