//! The live path in virtual time (2026-12-17): a recorded day's events through the reader's
//! queue, the relay (`market_providers::live`) and the ingest, with the relay's clock as it runs
//! live. Evidence for the relay's clock fix, and the timeline the ingest bench can play on
//! (`BENCH_RELAY`).
//!
//! What is modelled, per event in read order:
//!
//! - the relay takes it when it is read and the relay is free, and waits for a slot in its
//!   channel to the ingest (`LIVE_CHANNEL` slots, freed as the ingest takes items);
//! - once a second the relay's idle tick adds a mark and a clock: the wall (`Rule::Wall`, until
//!   2026-12-17) or never past an event still waiting (`Rule::Held`);
//! - the ingest takes items in order and spends `full_ns` on a print the chart engine takes and
//!   `late_ns` on one it refuses as late (it returns early on those).
//!
//! The two costs are fitted to the day's logged lag and throughput ("latency budget"), never to
//! the prints that went missing: those are what the model is then checked against.

use std::collections::VecDeque;

pub(crate) const SEC: i64 = 1_000_000_000;
/// `market_providers`' `LIVE_CHANNEL`, which it does not export.
const LIVE_CHANNEL: usize = 131_072;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// No queue at all: the clock is each event's receive second (a rebuild's clock).
    Rebuild,
    /// The idle tick says the wall, whatever is waiting.
    Wall,
    /// The idle tick says the wall only when nothing is waiting.
    Held,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Advance(i64),
    Clock(i64),
    /// The event itself.
    Event,
}

/// What [`Relay::next`] puts in front of an event, and when the ingest takes each of it.
pub(crate) struct Relay {
    rule: Rule,
    slots: usize,
    /// When each item now in the channel was taken by the ingest (read order).
    taken: VecDeque<i64>,
    next_tick: i64,
    last_mark: i64,
    last_d: i64,
    /// The last idle tick's time.
    told: i64,
    /// The relay is free again.
    sent: i64,
    /// The ingest is free again.
    pub(crate) free: i64,
    /// The ingest stands still from each instant for so long, once (epoch ns, ns): the session
    /// boundaries' stalls, where the logs show one the per-print costs cannot make.
    pub(crate) stalls: Vec<(i64, i64)>,
    /// The worst wait of an event in front of the relay.
    pub(crate) upstream_max: i64,
}

impl Relay {
    pub(crate) fn new(rule: Rule, start: i64) -> Relay {
        Relay {
            rule,
            slots: LIVE_CHANNEL,
            taken: VecDeque::new(),
            next_tick: start + SEC / 2,
            last_mark: i64::MIN,
            last_d: i64::MIN,
            told: i64::MIN,
            sent: start,
            free: start,
            stalls: Vec::new(),
            upstream_max: 0,
        }
    }

    fn mark(&mut self, t: i64, out: &mut Vec<(i64, Item)>, at: i64) {
        let m = t.div_euclid(SEC) * SEC;
        if m > self.last_mark {
            self.last_mark = m;
            out.push((at, Item::Advance(m)));
        }
    }

    /// Everything the ingest takes up to and including the event read at `r`, in order, each with
    /// the earliest time it can take it. The caller applies the items and reports the event's
    /// cost with [`Relay::spent`].
    pub(crate) fn next(&mut self, r: i64, out: &mut Vec<(i64, Item)>) {
        out.clear();
        let d = r.max(self.last_d);
        if self.rule == Rule::Rebuild {
            self.last_d = d;
            self.free = d;
            self.sent = d;
            let before = self.last_mark;
            self.mark(d, out, d);
            if self.last_mark > before {
                out.push((d, Item::Clock(self.last_mark)));
            }
            out.push((d, Item::Event));
            return;
        }
        while self.next_tick <= self.sent.max(d) {
            let at = self.next_tick.max(self.sent);
            self.next_tick += SEC;
            let told = match self.rule {
                Rule::Held if d <= at => self.last_d.max(self.told),
                _ => at,
            };
            if told == i64::MIN {
                continue;
            }
            self.told = told;
            self.mark(told, out, at);
            out.push((at, Item::Clock(told)));
        }
        let picked = self.sent.max(d);
        self.upstream_max = self.upstream_max.max(picked - d);
        let slot = if self.taken.len() >= self.slots {
            self.taken.pop_front().expect("slots > 0")
        } else {
            i64::MIN
        };
        self.sent = picked.max(slot);
        self.last_d = d;
        self.mark(d, out, self.sent);
        out.push((self.sent, Item::Event));
    }

    /// The ingest starts an item it could take at `at`.
    pub(crate) fn start(&mut self, at: i64) -> i64 {
        self.free = self.free.max(at);
        while let Some(&(from, ns)) = self.stalls.first()
            && self.free >= from
        {
            self.stalls.remove(0);
            self.free += ns;
        }
        self.free
    }

    /// The event [`Relay::next`] ended with started at `at` and cost `ns`.
    pub(crate) fn spent(&mut self, at: i64, ns: i64) {
        self.free = at + ns;
        if self.rule != Rule::Rebuild {
            self.taken.push_back(at);
        }
    }
}

/// `0930=16+1600=5.5`: one-off stalls (ET, seconds), in time order; a bare number is the opening
/// bell's. `t0` is 04:00.
pub(crate) fn stalls(spec: &str, t0: i64) -> Vec<(i64, i64)> {
    spec.split('+')
        .map(|p| {
            let (at, s) = p.split_once('=').unwrap_or(("0930", p));
            let hm: i64 = at.parse().expect("HHMM");
            let from = t0 + ((hm / 100 - 4) * 60 + hm % 100) * 60 * SEC;
            (from, (s.parse::<f64>().expect("seconds") * 1e9) as i64)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use market_archive::reader::SymbolReader;
    use market_events::MarketEvent;
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// One print on disk, 24 bytes: receive ns, execution ns, symbol, size << 3 | flags (1 = in a
    /// session, 2 = counted by its conditions, 4 = a duplicate).
    type Raw = (i64, i64, u32, u32);

    fn env(k: &str) -> String {
        std::env::var(k).unwrap_or_else(|_| panic!("{k}"))
    }

    fn files() -> Vec<(String, std::path::PathBuf)> {
        crate::bgood::rebuild::dir_files(std::path::Path::new(&env("RM_FEED"))).unwrap()
    }

    /// The day's prints in receive order, as [`Raw`] records in `RM_EV`.
    #[test]
    #[ignore = "manual: reads a recorded day"]
    fn relay_dump() {
        use std::hash::{Hash, Hasher};
        use std::io::Write;
        let date: chrono::NaiveDate = env("RM_DAY").parse().unwrap();
        let t0 = market_events::session::et(date, 4, 0, 0, 0).unwrap().0;
        let end = market_events::session::et(date, 20, 0, 0, 0).unwrap().0;
        let files = files();
        let (next, all) = (AtomicUsize::new(0), Mutex::new(Vec::<Raw>::new()));
        std::thread::scope(|sc| {
            for _ in 0..6 {
                sc.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((sym, p)) = files.get(i) else { return };
                        let mut v = Vec::new();
                        let mut seen = HashSet::<u64>::new();
                        for e in SymbolReader::open(p).unwrap() {
                            let MarketEvent::Trade(t) = e.unwrap().event else {
                                continue;
                            };
                            let r = t.receive_ts.map_or(t.event_ts.0, |r| r.0);
                            if t.symbol != *sym || r < t0 || r >= end + 600 * SEC {
                                continue;
                            }
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            (t.event_ts.0, t.source_seq, &t.exchange).hash(&mut h);
                            let dup = !seen.insert(h.finish());
                            let eff = t.effect();
                            let flags = u32::from(t.session.is_some())
                                | u32::from(eff.updates_volume || eff.updates_ohlc) << 1
                                | u32::from(dup) << 2;
                            let size = t.size.min((1 << 29) - 1) as u32;
                            v.push((r, t.event_ts.0, i as u32, size << 3 | flags));
                        }
                        all.lock().unwrap().append(&mut v);
                    }
                });
            }
        });
        let mut ev = all.into_inner().unwrap();
        ev.sort_unstable();
        let mut f = std::io::BufWriter::with_capacity(
            1 << 22,
            std::fs::File::create(env("RM_EV")).unwrap(),
        );
        for (r, t, s, z) in &ev {
            f.write_all(&r.to_le_bytes()).unwrap();
            f.write_all(&t.to_le_bytes()).unwrap();
            f.write_all(&s.to_le_bytes()).unwrap();
            f.write_all(&z.to_le_bytes()).unwrap();
        }
        f.flush().unwrap();
        println!("{date}: {} prints, {} symbols", ev.len(), files.len());
    }

    /// `RM_DAY`, `RM_FEED` (dir of .swa, for the symbols' order), `RM_EV` (the dump), `RM_SYMS` (a
    /// ToD file whose present symbols count), `RM_RUNS=<rule>:<full µs>:<late µs>,...`.
    #[test]
    #[ignore = "manual: reads a recorded day"]
    fn relay_loss() {
        use std::io::Read;
        let date: chrono::NaiveDate = env("RM_DAY").parse().unwrap();
        let t0 = market_events::session::et(date, 4, 0, 0, 0).unwrap().0;
        let end = market_events::session::et(date, 20, 0, 0, 0).unwrap().0;
        let files = files();
        let wanted: HashSet<String> = std::fs::read_to_string(env("RM_SYMS"))
            .unwrap()
            .lines()
            .filter_map(|l| l.strip_prefix("P\t").map(str::to_string))
            .collect();
        let in_file: Vec<bool> = files.iter().map(|(s, _)| wanted.contains(s)).collect();
        // Minutes are the server log's: they start at the second its "last minute" lines end on.
        let phase = std::env::var("RM_PHASE").map_or(0, |p| p.parse::<i64>().unwrap()) * SEC;
        let settle = 2 * SEC;
        for run in env("RM_RUNS").split(',') {
            let mut q = run.split(':');
            let rule = match q.next().unwrap() {
                "rebuild" => Rule::Rebuild,
                "wall" => Rule::Wall,
                "held" => Rule::Held,
                r => panic!("{r}"),
            };
            let mut us = || (q.next().unwrap().parse::<f64>().unwrap() * 1e3) as i64;
            let (fns, lns) = (us(), us());
            let mut m = Relay::new(rule, t0);
            // A fourth field: stalls.
            m.stalls = q.next().map(|s| stalls(s, t0)).unwrap_or_default();
            let mut wm = vec![i64::MIN; files.len()];
            let (mut clock, mut told, mut told_at) = (i64::MIN, i64::MIN, i64::MIN);
            let mut items = Vec::new();
            // Per 5-minute bucket: prints, kept by the engine, kept by b-good, and their shares.
            let mut kept: HashMap<i64, [u64; 6]> = HashMap::new();
            // Per log minute: lag in 0.1 s steps, events, the worst wait upstream, the newest
            // wait at the minute's end (events then in front of the relay).
            let mut mins: HashMap<i64, (HashMap<i64, u64>, u64, i64, i64)> = HashMap::new();
            let mut f = std::io::BufReader::with_capacity(
                1 << 22,
                std::fs::File::open(env("RM_EV")).unwrap(),
            );
            let mut b = [0u8; 24];
            while f.read_exact(&mut b).is_ok() {
                let i8 = |o: usize| i64::from_le_bytes(b[o..o + 8].try_into().unwrap());
                let i4 = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
                let (r, ts, sym, z) = (i8(0), i8(8), i4(16) as usize, i4(20));
                let (flags, size) = (z & 7, (z >> 3) as u64);
                m.next(r, &mut items);
                for &(at, it) in &items {
                    match it {
                        Item::Advance(t) => clock = clock.max(t),
                        Item::Clock(t) => {
                            told = t;
                            told_at = m.start(at);
                        }
                        Item::Event => {
                            let a = m.start(at);
                            let w = wm[sym].max(clock);
                            let base_end = ts.div_euclid(10 * SEC) * 10 * SEC + 10 * SEC;
                            let late = w != i64::MIN && w >= base_end + settle;
                            let mn = mins.entry((a - phase).div_euclid(60 * SEC)).or_default();
                            *mn.0.entry((a - r) / 100_000_000).or_default() += 1;
                            mn.1 += 1;
                            mn.2 = mn.2.max(at - r);
                            mn.3 = at - r;
                            if flags & 5 == 1 && !late {
                                wm[sym] = wm[sym].max(ts);
                            }
                            // b-good decides a 15 s bar two seconds after its end by the decision
                            // clock (the clock item, carried forward 2 s at most).
                            let now = told + (a - told_at).clamp(0, 2 * SEC);
                            let slot_end = ts.div_euclid(15 * SEC) * 15 * SEC + 15 * SEC;
                            let gone = rule != Rule::Rebuild && now >= slot_end + 2 * SEC;
                            if flags == 3 && in_file[sym] && ts >= t0 && ts < end {
                                let k = kept.entry((ts - t0).div_euclid(300 * SEC)).or_default();
                                k[0] += 1;
                                k[3] += size;
                                if !late {
                                    k[1] += 1;
                                    k[4] += size;
                                    if !gone {
                                        k[2] += 1;
                                        k[5] += size;
                                    }
                                }
                            }
                            m.spent(a, if late { lns } else { fns });
                        }
                    }
                }
            }
            let sum = |i: usize| kept.values().map(|k| k[i]).sum::<u64>();
            println!(
                "== {run}: prints {} engine-late {} bgood-late {} upstream max {:.1}s",
                sum(0),
                sum(0) - sum(1),
                sum(1) - sum(2),
                m.upstream_max as f64 / 1e9
            );
            let mut bs: Vec<_> = kept.iter().collect();
            bs.sort();
            for (b, k) in bs {
                println!(
                    "bucket\t{b}\t{}\t{}\t{}\t{}\t{}\t{}",
                    k[0], k[1], k[2], k[3], k[4], k[5]
                );
            }
            let mut ms: Vec<_> = mins.into_iter().collect();
            ms.sort_by_key(|x| x.0);
            for (min, (h, n, up, up_end)) in ms {
                let mut h: Vec<_> = h.into_iter().collect();
                h.sort_unstable();
                let q = |p: f64| {
                    let mut c = 0;
                    h.iter()
                        .find(|x| {
                            c += x.1;
                            c as f64 >= p * n as f64
                        })
                        .map_or(0.0, |x| x.0 as f64 / 10.0)
                };
                let e = (min * 60 * SEC + phase - t0) / SEC + 4 * 3600 + 60;
                println!(
                    "min\t{:02}:{:02}:{:02}\t{n}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}",
                    e / 3600,
                    e / 60 % 60,
                    e % 60,
                    q(0.5),
                    q(0.95),
                    q(1.0),
                    up as f64 / 1e9,
                    up_end as f64 / 1e9
                );
            }
        }
    }
}
