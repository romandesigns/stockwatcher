//! Single fills into finished trades: flat to flat, from the first share bought to the last sold.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;

use super::import::{Fill, UNIT, Way};

/// One finished (or still open) trade of the real account.
#[derive(Clone, Debug, PartialEq)]
pub struct Trip {
    /// `<symbol>_<first day>_<n of that day>`: the same however much older history is added later,
    /// so a review stays on its trade.
    pub id: String,
    pub symbol: String,
    pub day: NaiveDate,
    pub at: Option<u32>,
    pub end_day: NaiveDate,
    pub end_at: Option<u32>,
    pub qty: f64,
    pub entry: f64,
    pub exit: f64,
    /// Dollars, fees included.
    pub result: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub symbol: String,
    pub day: NaiveDate,
    pub qty: f64,
    pub entry: f64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Paired {
    /// In the order they ended.
    pub trips: Vec<Trip>,
    pub open: Vec<Open>,
    /// Sells of shares never seen bought (before the first report, or a split): left out.
    pub orphans: usize,
}

type Key = (Way, i64, i64);
fn key(f: &Fill) -> Key {
    (f.way, f.qty, f.price)
}

/// Adds a report to what is there without doubling an overlap: of each identical fill of a day, as
/// many as the fuller of the two has. A time known by either is kept. Returns how many were new.
pub fn merge(have: &mut Vec<Fill>, add: &[Fill]) -> usize {
    let mut days: BTreeMap<NaiveDate, Vec<Fill>> = BTreeMap::new();
    for f in add {
        days.entry(f.day).or_default().push(f.clone());
    }
    let mut new = 0;
    for (day, mut add) in days {
        let mut old: Vec<Fill> = have.iter().filter(|f| f.day == day).cloned().collect();
        have.retain(|f| f.day != day);
        let mut spare: HashMap<Key, Vec<usize>> = HashMap::new();
        for (i, f) in old.iter().enumerate().rev() {
            spare.entry(key(f)).or_default().push(i);
        }
        let mut extra = Vec::new();
        let mut matched = 0;
        for f in &mut add {
            match spare.get_mut(&key(f)).and_then(Vec::pop) {
                Some(i) => {
                    matched += 1;
                    old[i].at = old[i].at.or(f.at);
                    f.at = old[i].at;
                }
                None => extra.push(f.clone()),
            }
        }
        new += extra.len();
        // The report holding the whole day also has its order right.
        if matched == old.len() {
            have.extend(add);
        } else {
            have.extend(old);
            have.extend(extra);
        }
    }
    have.sort_by_key(|f| f.day);
    new
}

#[derive(Default)]
struct Run {
    id: String,
    first: Option<(NaiveDate, Option<u32>)>,
    bought: (i128, i128, i128),
    sold: (i128, i128, i128),
}

pub fn pair(book: &BTreeMap<String, Vec<Fill>>) -> Paired {
    let mut out = Paired::default();
    for (symbol, fills) in book {
        let mut days: BTreeMap<NaiveDate, Vec<&Fill>> = BTreeMap::new();
        for f in fills {
            days.entry(f.day).or_default().push(f);
        }
        let (mut held, mut run): (i64, Option<Run>) = (0, None);
        for (day, mut fs) in days {
            if fs.iter().all(|f| f.at.is_some()) {
                fs.sort_by_key(|f| f.at);
            } else {
                // Without times the file's order can be wrong. When it would sell shares not
                // bought yet, the day's buys come first.
                let mut p = held;
                let short = fs.iter().any(|f| {
                    p += if f.way == Way::Buy { f.qty } else { -f.qty };
                    p < 0
                });
                if short {
                    fs.sort_by_key(|f| f.way == Way::Sell);
                }
            }
            let mut n = 0;
            for f in fs {
                let worth = |q: i64| i128::from(q) * i128::from(f.price);
                if f.way == Way::Buy {
                    let r = run.get_or_insert_with(|| {
                        n += 1;
                        Run {
                            id: format!("{symbol}_{day}_{}", n - 1),
                            first: Some((day, f.at)),
                            ..Run::default()
                        }
                    });
                    r.bought.0 += i128::from(f.qty);
                    r.bought.1 += worth(f.qty);
                    r.bought.2 += i128::from(f.amount);
                    held += f.qty;
                    continue;
                }
                let q = f.qty.min(held);
                if q < f.qty {
                    out.orphans += 1;
                }
                if q == 0 {
                    continue;
                }
                let Some(r) = run.as_mut() else { continue };
                r.sold.0 += i128::from(q);
                r.sold.1 += worth(q);
                r.sold.2 += i128::from(f.amount) * i128::from(q) / i128::from(f.qty);
                held -= q;
                if held == 0 {
                    let r = run.take().expect("a run is open");
                    let (first, at) = r.first.expect("set when it opened");
                    out.trips.push(Trip {
                        id: r.id,
                        symbol: symbol.clone(),
                        day: first,
                        at,
                        end_day: day,
                        end_at: f.at,
                        qty: r.bought.0 as f64 / UNIT,
                        entry: r.bought.1 as f64 / r.bought.0 as f64 / UNIT,
                        exit: r.sold.1 as f64 / r.sold.0 as f64 / UNIT,
                        result: (r.sold.2 - r.bought.2) as f64 / UNIT,
                    });
                }
            }
        }
        if let Some(r) = run {
            out.open.push(Open {
                symbol: symbol.clone(),
                day: r.first.expect("set when it opened").0,
                qty: held as f64 / UNIT,
                entry: r.bought.1 as f64 / r.bought.0 as f64 / UNIT,
            });
        }
    }
    out.trips
        .sort_by(|a, b| (a.end_day, a.end_at, &a.id).cmp(&(b.end_day, b.end_at, &b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::super::import::{REPORT, read};
    use super::*;

    fn book(text: &str) -> BTreeMap<String, Vec<Fill>> {
        let mut b: BTreeMap<String, Vec<Fill>> = BTreeMap::new();
        for (s, f) in read(text).fills {
            b.entry(s).or_default().push(f);
        }
        b
    }
    fn f(way: Way, qty: f64, price: f64, at: Option<u32>) -> Fill {
        Fill {
            day: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            at,
            way,
            qty: (qty * UNIT) as i64,
            price: (price * UNIT) as i64,
            amount: (qty * price * UNIT).round() as i64,
        }
    }
    fn results(fills: Vec<Fill>) -> (Vec<i64>, usize, usize) {
        let p = pair(&BTreeMap::from([("A".to_string(), fills)]));
        let cents = p.trips.iter().map(|t| (t.result * 100.0).round() as i64);
        (cents.collect(), p.open.len(), p.orphans)
    }

    #[test]
    fn a_report_pairs_into_trades_with_its_fees() {
        let p = pair(&book(REPORT));
        assert_eq!((p.trips.len(), p.open.len(), p.orphans), (1, 1, 1));
        let t = &p.trips[0];
        assert_eq!(t.id, "ABCD_2026-12-11_0");
        assert!((t.result - 14.98).abs() < 1e-9 && (t.exit - 2.35).abs() < 1e-9);
        assert_eq!(p.open[0].symbol, "EFGH");
    }

    #[test]
    fn order_and_fractions() {
        use Way::{Buy, Sell};
        let t = |h: u32| Some(h * 3600);
        let two = vec![
            f(Sell, 10.0, 2.0, t(13)),
            f(Buy, 10.0, 1.0, t(9)),
            f(Sell, 10.0, 2.0, t(10)),
            f(Buy, 10.0, 3.0, t(12)),
        ];
        assert_eq!(results(two), (vec![1000, -1000], 0, 0));
        // No times and the file has it backwards.
        assert_eq!(
            results(vec![f(Sell, 10.0, 2.0, None), f(Buy, 10.0, 1.0, None)]),
            (vec![1000], 0, 0)
        );
        assert_eq!(
            results(vec![
                f(Buy, 0.1, 1.0, None),
                f(Buy, 0.2, 1.0, None),
                f(Sell, 0.3, 2.0, None)
            ]),
            (vec![30], 0, 0)
        );
        // More sold than ever bought: the bought part is still a trade.
        assert_eq!(
            results(vec![f(Buy, 5.0, 1.0, None), f(Sell, 10.0, 2.0, None)]),
            (vec![500], 0, 1)
        );
    }

    #[test]
    fn the_same_report_twice_adds_nothing_and_overlaps_fill_in() {
        use Way::{Buy, Sell};
        let mut have = Vec::new();
        let report = [
            f(Buy, 1.0, 1.0, None),
            f(Buy, 1.0, 1.0, None),
            f(Sell, 2.0, 2.0, None),
        ];
        // The first report ended mid-day: one of the two identical buys.
        assert_eq!(merge(&mut have, &report[..1]), 1);
        assert_eq!(merge(&mut have, &report), 2);
        assert_eq!(merge(&mut have, &report), 0);
        assert_eq!(have, report);
        // A list with times completes it, and a later one without does not lose them.
        let timed = [
            f(Buy, 1.0, 1.0, Some(1)),
            f(Buy, 1.0, 1.0, Some(2)),
            f(Sell, 2.0, 2.0, Some(3)),
        ];
        assert_eq!(merge(&mut have, &timed), 0);
        assert_eq!(merge(&mut have, &report), 0);
        assert_eq!(have, timed);
    }
}
