//! What each WebSocket connection is sent, counted by frame type (Rust-offload batch A0).
//!
//! The offload audit's biggest item (one frame per print per chart) rested on an arithmetic
//! estimate. These counters replace it with figures: frames and bytes per type over the
//! connection's life, and its busiest wall second, which is what a phone has to keep up with at
//! the open. They change nothing that is sent.
//!
//! **Cost:** per frame, a prefix read of the JSON (`type` is written first by every serializer
//! of a frequent frame), a scan of a short vector, a few integer adds and one `Instant::now()`.
//! No lock, no shared state: the counters belong to the connection's own task.
//!
//! One `ws client traffic` line is logged when the connection ends (however it ends: it is
//! written on drop), and a `debug` one every [`REPORT_EVERY`] while it lives.

use std::time::{Duration, Instant};

/// How often a living connection logs its figures (at `debug`).
pub const REPORT_EVERY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub frames: u64,
    pub bytes: u64,
}

impl Count {
    fn add(&mut self, bytes: usize) {
        self.frames += 1;
        self.bytes += bytes as u64;
    }
}

/// One connection's counters.
#[derive(Debug)]
pub struct Traffic {
    /// The client's name from its `hello` ("mobile", "web-dashboard", …), once known.
    pub client: Option<String>,
    since: Instant,
    reported: Instant,
    total: Count,
    /// By frame type, in first-seen order (about a dozen on a busy connection).
    kinds: Vec<(String, Count)>,
    second: Instant,
    this_second: Count,
    /// The busiest second by frames and the busiest by bytes (not necessarily the same one).
    peak: Count,
}

/// The frame's `type` when the frame starts with it; `"other"` for the few small frames built
/// with their keys sorted (`error`).
fn kind(json: &str) -> &str {
    json.strip_prefix(r#"{"type":""#)
        .and_then(|rest| rest.split_once('"'))
        .map_or("other", |(t, _)| t)
}

impl Default for Traffic {
    fn default() -> Self {
        let now = Instant::now();
        Traffic {
            client: None,
            since: now,
            reported: now,
            total: Count::default(),
            kinds: Vec::new(),
            second: now,
            this_second: Count::default(),
            peak: Count::default(),
        }
    }
}

impl Traffic {
    pub fn record(&mut self, json: &str) {
        self.record_at(json, Instant::now());
    }

    fn record_at(&mut self, json: &str, now: Instant) {
        if now.duration_since(self.second) >= Duration::from_secs(1) {
            self.roll(now);
        }
        self.total.add(json.len());
        self.this_second.add(json.len());
        let k = kind(json);
        match self.kinds.iter_mut().find(|(n, _)| n == k) {
            Some((_, c)) => c.add(json.len()),
            None => {
                let mut c = Count::default();
                c.add(json.len());
                self.kinds.push((k.to_owned(), c));
            }
        }
        if now.duration_since(self.reported) >= REPORT_EVERY {
            self.reported = now;
            if tracing::enabled!(tracing::Level::DEBUG) {
                tracing::debug!(
                    client = self.client.as_deref(),
                    "ws client traffic so far: {}",
                    self.line(now)
                );
            }
        }
    }

    fn roll(&mut self, now: Instant) {
        self.peak.frames = self.peak.frames.max(self.this_second.frames);
        self.peak.bytes = self.peak.bytes.max(self.this_second.bytes);
        self.this_second = Count::default();
        self.second = now;
    }

    pub fn total(&self) -> Count {
        self.total
    }

    pub fn of(&self, kind: &str) -> Count {
        self.kinds
            .iter()
            .find(|(n, _)| n == kind)
            .map(|(_, c)| *c)
            .unwrap_or_default()
    }

    /// `12.0 s, 340.1 frames/s, 88.0 KB/s, peak second 900 frames 210.0 KB; tape.trade 120.0/s
    /// 30.1 KB/s; …`, the busiest types first.
    fn line(&self, now: Instant) -> String {
        let secs = now.duration_since(self.since).as_secs_f64().max(0.001);
        let kb = |b: u64| b as f64 / 1000.0;
        let peak_frames = self.peak.frames.max(self.this_second.frames);
        let peak_bytes = self.peak.bytes.max(self.this_second.bytes);
        let mut out = format!(
            "{secs:.1} s, {:.1} frames/s, {:.1} KB/s, peak second {peak_frames} frames {:.1} KB",
            self.total.frames as f64 / secs,
            kb(self.total.bytes) / secs,
            kb(peak_bytes),
        );
        let mut kinds: Vec<&(String, Count)> = self.kinds.iter().collect();
        kinds.sort_by_key(|(_, c)| std::cmp::Reverse(c.bytes));
        for (name, c) in kinds {
            out.push_str(&format!(
                "; {name} {} ({:.1}/s) {:.1} KB ({:.1} KB/s)",
                c.frames,
                c.frames as f64 / secs,
                kb(c.bytes),
                kb(c.bytes) / secs,
            ));
        }
        out
    }
}

impl Drop for Traffic {
    fn drop(&mut self) {
        // A probe or a refused hello sends next to nothing: not worth a line.
        if self.total.frames > 10 {
            tracing::info!(
                client = self.client.as_deref(),
                "ws client traffic: {}",
                self.line(Instant::now())
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_type_and_finds_the_busiest_second() {
        let mut t = Traffic::default();
        let t0 = t.since;
        let tape = r#"{"type":"tape.trade","symbol":"SMPL"}"#;
        let upd = r#"{"type":"chart.update","symbol":"SMPL"}"#;
        for i in 0..3 {
            t.record_at(tape, t0 + Duration::from_millis(i));
        }
        t.record_at(upd, t0 + Duration::from_millis(1500));
        t.record_at(
            r#"{"code":"x","type":"error"}"#,
            t0 + Duration::from_millis(1600),
        );
        assert_eq!(t.total().frames, 5);
        assert_eq!(
            t.of("tape.trade"),
            Count {
                frames: 3,
                bytes: 3 * tape.len() as u64
            }
        );
        assert_eq!(t.of("chart.update").frames, 1);
        assert_eq!(t.of("other").frames, 1);
        assert_eq!(t.peak.frames, 3);
        let line = t.line(t0 + Duration::from_secs(2));
        assert!(line.contains("2.5 frames/s"), "{line}");
        assert!(line.contains("tape.trade 3 (1.5/s)"), "{line}");
    }
}
