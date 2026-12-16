//! The loop's training rows: every b-good-2 candidate the live server screened, with the 46
//! features exactly as the live model read them, the live margin, the picker's B0 context and
//! the candidate's own outcome once its 30 minutes are over ([`crate::ai::outcome`]).
//!
//! Train/serve parity is the point of logging here rather than rebuilding features at night: a
//! challenger learns from the numbers the server computed, so it can never learn something the
//! server will not see live (00-PLAN.md section 3, gap 3).
//!
//! # File
//!
//! `<archive>/ai/rows/<date>.rows` while the day is written (plain, appended by one writer
//! thread, so a crash loses at most the last partial record, which readers skip), and
//! `<date>.rows.zst` once the nightly loop has compacted it (one zstd frame of the same bytes).
//!
//! Header: `SWAIROW1`, then `u16` feature count. Records, little-endian:
//! `u8` symbol length, symbol bytes, `i64` decision ns, `f32` price, `f32` live margin, `f32`
//! entry price, `f32` return at the end (or at the exit), `f32` best excursion, `f32` worst
//! excursion, `u8` flags ([`F_B0_RECENT`] …), then the features as `f32`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 8] = b"SWAIROW1";
/// The symbol had a B0 alert in the 30 minutes up to the decision (the picker skips it).
pub const F_B0_RECENT: u8 = 1;
/// The outcome: +10 % before −5 % within 30 minutes of the entry ([`crate::ai::outcome`]).
pub const F_GOOD: u8 = 2;
/// The −5 % came first.
pub const F_MISS: u8 = 4;
/// No price at the entry instant (counts as not GOOD).
pub const F_NO_ENTRY: u8 = 8;
/// The live picker took it (a b-good-2 pick, sent or not).
pub const F_PICKED: u8 = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub symbol: String,
    pub ns: i64,
    pub px: f32,
    pub margin: f32,
    pub entry: f32,
    pub ret: f32,
    pub mfe: f32,
    pub mae: f32,
    pub flags: u8,
    pub x: Vec<f32>,
}

impl Row {
    pub fn good(&self) -> bool {
        self.flags & F_GOOD != 0
    }
    pub fn b0_recent(&self) -> bool {
        self.flags & F_B0_RECENT != 0
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        let s = self.symbol.as_bytes();
        out.push(s.len().min(255) as u8);
        out.extend_from_slice(&s[..s.len().min(255)]);
        out.extend_from_slice(&self.ns.to_le_bytes());
        for v in [
            self.px,
            self.margin,
            self.entry,
            self.ret,
            self.mfe,
            self.mae,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(self.flags);
        for v in &self.x {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}

pub fn header(nf: usize) -> Vec<u8> {
    let mut h = MAGIC.to_vec();
    h.extend_from_slice(&(nf as u16).to_le_bytes());
    h
}

pub fn dir(archive_root: &Path) -> PathBuf {
    archive_root.join("ai").join("rows")
}

/// Decodes a whole file's bytes (plain or zstd). A torn last record is dropped.
pub fn decode(bytes: &[u8]) -> Result<(usize, Vec<Row>), String> {
    let mut rows = Vec::new();
    let nf = for_each(bytes, |r| rows.push(r))?;
    Ok((nf, rows))
}

/// Streams the records of a file's bytes; returns the feature count.
pub fn for_each(bytes: &[u8], mut f: impl FnMut(Row)) -> Result<usize, String> {
    if bytes.len() < 10 || &bytes[..8] != MAGIC {
        return Err("not a rows file".into());
    }
    let nf = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let mut i = 10;
    let fixed = 8 + 6 * 4 + 1 + nf * 4;
    while i < bytes.len() {
        let l = bytes[i] as usize;
        if i + 1 + l + fixed > bytes.len() {
            break;
        }
        let symbol = String::from_utf8_lossy(&bytes[i + 1..i + 1 + l]).into_owned();
        let mut p = i + 1 + l;
        let ns = i64::from_le_bytes(bytes[p..p + 8].try_into().expect("8"));
        p += 8;
        let mut fl = [0f32; 6];
        for v in fl.iter_mut() {
            *v = f32::from_le_bytes(bytes[p..p + 4].try_into().expect("4"));
            p += 4;
        }
        let flags = bytes[p];
        p += 1;
        let x = (0..nf)
            .map(|k| f32::from_le_bytes(bytes[p + 4 * k..p + 4 * k + 4].try_into().expect("4")))
            .collect();
        f(Row {
            symbol,
            ns,
            px: fl[0],
            margin: fl[1],
            entry: fl[2],
            ret: fl[3],
            mfe: fl[4],
            mae: fl[5],
            flags,
            x,
        });
        i = p + 4 * nf;
    }
    Ok(nf)
}

/// Reads a day's rows file, plain or compacted; `None` when there is none.
pub fn read_day_bytes(archive_root: &Path, date: &str) -> Option<Vec<u8>> {
    let d = dir(archive_root);
    if let Ok(b) = std::fs::read(d.join(format!("{date}.rows.zst"))) {
        return zstd::decode_all(&b[..]).ok();
    }
    std::fs::read(d.join(format!("{date}.rows"))).ok()
}

/// The dates that have a rows file, sorted.
pub fn days(archive_root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir(archive_root))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    let d = n
                        .strip_suffix(".rows.zst")
                        .or_else(|| n.strip_suffix(".rows"))?;
                    (d.len() == 10).then(|| d.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.dedup();
    v
}

/// Compacts a finished day's plain file into `.rows.zst` (verified by decoding it back), then
/// removes the plain one.
pub fn compact(archive_root: &Path, date: &str) -> std::io::Result<bool> {
    let d = dir(archive_root);
    let plain = d.join(format!("{date}.rows"));
    let Ok(raw) = std::fs::read(&plain) else {
        return Ok(false);
    };
    let z = zstd::encode_all(&raw[..], 9)?;
    let back = zstd::decode_all(&z[..])?;
    if back != raw {
        return Err(std::io::Error::other("zstd round trip differs"));
    }
    let tmp = d.join(format!("{date}.rows.zst.tmp"));
    std::fs::write(&tmp, &z)?;
    std::fs::rename(&tmp, d.join(format!("{date}.rows.zst")))?;
    std::fs::remove_file(plain)?;
    Ok(true)
}

/// Rewrites an old compacted day keeping only the rows `keep` accepts (its training sample),
/// under the same name. Returns false when the day is already thin or absent.
pub fn thin(archive_root: &Path, date: &str, keep: impl Fn(&Row) -> bool) -> std::io::Result<bool> {
    let d = dir(archive_root);
    let marker = d.join(format!("{date}.thin"));
    if marker.exists() {
        return Ok(false);
    }
    let p = d.join(format!("{date}.rows.zst"));
    let Ok(z) = std::fs::read(&p) else {
        return Ok(false);
    };
    let raw = zstd::decode_all(&z[..])?;
    let mut out = Vec::new();
    let mut nf_seen = 0;
    let nf = for_each(&raw, |r| {
        if keep(&r) {
            r.encode(&mut out);
        }
        nf_seen += 1;
    })
    .map_err(std::io::Error::other)?;
    let mut body = header(nf);
    body.extend_from_slice(&out);
    let tmp = d.join(format!("{date}.rows.zst.tmp"));
    std::fs::write(&tmp, zstd::encode_all(&body[..], 9)?)?;
    std::fs::rename(&tmp, &p)?;
    std::fs::write(marker, format!("{nf_seen}\n"))?;
    Ok(true)
}

/// The server's writer: one thread appending a day's records as they resolve. Never blocks the
/// caller: a full queue drops and counts (logged).
pub struct Writer {
    tx: std::sync::mpsc::SyncSender<(String, Vec<u8>)>,
    dropped: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Writer {
    pub fn spawn(archive_root: PathBuf, nf: usize) -> Writer {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(String, Vec<u8>)>(256);
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        std::thread::Builder::new()
            .name("ai-rows".into())
            .spawn(move || {
                let d = dir(&archive_root);
                let mut cur: Option<(String, std::fs::File)> = None;
                let mut rows = 0u64;
                while let Ok((date, buf)) = rx.recv() {
                    if cur.as_ref().is_none_or(|(c, _)| *c != date) {
                        if let Some((c, _)) = cur.take() {
                            tracing::info!(day = %c, rows, "ai: rows file closed");
                        }
                        rows = 0;
                        let _ = std::fs::create_dir_all(&d);
                        let p = d.join(format!("{date}.rows"));
                        let fresh = !p.exists();
                        match std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&p)
                        {
                            Ok(mut f) => {
                                if fresh && f.write_all(&header(nf)).is_err() {
                                    continue;
                                }
                                cur = Some((date.clone(), f));
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, "ai: rows file not opened");
                                continue;
                            }
                        }
                    }
                    if let Some((_, f)) = cur.as_mut() {
                        rows += 1;
                        if let Err(e) = f.write_all(&buf) {
                            tracing::warn!(error = %e, "ai: rows not written");
                        }
                    }
                }
            })
            .expect("ai-rows thread");
        Writer { tx, dropped }
    }

    /// Hands a batch of encoded records of `date` to the thread.
    pub fn send(&self, date: String, buf: Vec<u8>) {
        if buf.is_empty() {
            return;
        }
        if self.tx.try_send((date, buf)).is_err() {
            let n = self
                .dropped
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                + 1;
            if n.is_power_of_two() {
                tracing::warn!(batches = n, "ai: rows writer queue full; batch dropped");
            }
        }
    }
}

/// Reads all of a reader (helper for tests and tools).
pub fn read_all(mut r: impl Read) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    r.read_to_end(&mut v)?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_torn_tail() {
        let r = Row {
            symbol: "ABCD".into(),
            ns: 123,
            px: 1.5,
            margin: -0.4,
            entry: 1.52,
            ret: 0.1,
            mfe: 0.12,
            mae: -0.01,
            flags: F_GOOD | F_PICKED,
            x: vec![1.0, f32::NAN, 3.0],
        };
        let mut b = header(3);
        r.encode(&mut b);
        r.encode(&mut b);
        b.truncate(b.len() - 3);
        let (nf, rows) = decode(&b).unwrap();
        assert_eq!(nf, 3);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].symbol, "ABCD");
        assert!(rows[0].good() && rows[0].x[1].is_nan());
    }
}
