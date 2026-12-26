//! The practice account across a restart (owner, 2026-12-26: a release ended the trades he had open
//! in replay). Every deploy restarts the server, and the simulator lives in memory, so until now
//! each one emptied the account and sent the replay back to its first minute.
//!
//! One file per market (`DATA_DIR/paper-trades/<market>-account.json`): the whole simulated account
//! and, for the replay, the day and the instant it stood at. Both are read under the account's lock,
//! so the file is always one moment: the replay comes back at the time the account was saved at and
//! runs on from there. A crash loses at most the last second or two of both, never one without the
//! other.
//!
//! - **Replay, account in use** (any order or trade since its last reset): the same day, the same
//!   instant, **paused**, so nothing trades while nobody is looking. Getting there re-reads the day
//!   like a seek does.
//! - **Replay, account untouched**: only the day is kept; it opens at `REPLAY_START` as ever, which
//!   costs far less than a rebuild to the afternoon that nobody asked for.
//! - **Live simulator**: the account alone. Prints from while the server was down are gone, so a
//!   stop they would have hit is hit by the first print after it, at that print's price.
//!
//! What still empties the account, on purpose: a seek, a day switch and `paper.reset`. Orders sent
//! to Alpaca paper are Alpaca's and are not kept here.
//!
//! The file is written from a task of its own, once a second and only when something moved; the
//! ingest path is untouched but for the lock it already takes. The last write is at shutdown
//! ([`crate::Market::save_practice`]).

use std::io;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use paper_broker::Broker;
use serde::{Deserialize, Serialize};

/// Bumped when the account's shape changes in a way old files cannot be read as.
const VERSION: u32 = 1;

/// Where a replay stood.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub day: NaiveDate,
    /// Virtual time, epoch ns.
    pub at_ns: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Saved {
    v: u32,
    /// `None` on the live market.
    pub place: Option<Place>,
    pub broker: Broker,
}

impl Saved {
    /// `broker` as of `place`. The place never lies before the account's own last event, or the
    /// prints it already used would reach it a second time.
    pub fn new(broker: &Broker, place: Option<Place>) -> Self {
        let last = broker.last_event().unwrap_or(0).saturating_mul(1_000_000);
        Saved {
            v: VERSION,
            place: place.map(|p| Place {
                at_ns: p.at_ns.max(last),
                ..p
            }),
            broker: broker.to_save(),
        }
    }

    pub fn write(&self, file: &Path) -> io::Result<()> {
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
            return Err(io::Error::other("no such file name"));
        };
        std::fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec(self)?;
        crate::settings::write_atomic(dir, &name.to_string_lossy(), &bytes)
    }
}

/// The file of `market` (`live` or `replay`) under `dir`.
pub fn file(dir: &Path, market: &str) -> PathBuf {
    dir.join(format!("{market}-account.json"))
}

/// The saved account, or `None` for a first start. A file that cannot be read is moved aside
/// (`*.corrupt`) and the account starts flat: not worth refusing to start for.
pub fn read(file: &Path) -> Option<Saved> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(file = %file.display(), error = %e, "practice account unreadable; starting flat");
            return None;
        }
    };
    match serde_json::from_slice::<Saved>(&bytes) {
        Ok(s) if s.v == VERSION => Some(s),
        other => {
            let why = other
                .err()
                .map_or("another version".into(), |e| e.to_string());
            tracing::warn!(file = %file.display(), error = %why, "practice account unreadable; starting flat");
            let _ = std::fs::rename(file, file.with_extension("corrupt"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_set_aside_and_never_blocks_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(dir.path(), "replay");
        assert!(read(&f).is_none(), "first start");
        std::fs::write(&f, "{\"v\":1,").unwrap();
        assert!(read(&f).is_none());
        assert!(!f.exists() && f.with_extension("corrupt").exists());
        Saved::new(&Broker::new(), None).write(&f).unwrap();
        assert!(read(&f).unwrap().broker.untouched());
    }
}
