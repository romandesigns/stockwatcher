//! The nightly loop's tree trainer: gradient-boosted trees for `binary:logistic`, histogram
//! splits, depth-wise growth, written in the b-good text format ([`crate::bgood::XgbModel`]) so a
//! challenger is evaluated, served and hot-swapped by the very evaluator that serves the frozen
//! finalist.
//!
//! # Why not XGBoost itself
//!
//! The finalists were fitted with XGBoost 3.4 (Python) on the research PC. The nightly loop runs
//! on the VPS inside the server image, which is distroless (no Python, no C++ runtime beyond
//! libc), and the workspace's rule is that heavy work is Rust. XGBoost through FFI would add the
//! C++ library to the image (the reason `xgb.rs` evaluates natively). So the loop trains with this
//! file: the same model family and the finalist's hyperparameters (`research/v2/bgood/common.py`
//! `xgb_fit`: depth 6, 300 rounds, learning rate 0.05, subsample 0.8, colsample_bytree 0.8,
//! min_child_weight 20, lambda 1, no gamma), the same split semantics (`x < cond` goes left, NaN
//! takes the learned default branch), and the same `hist` idea (at most 254 quantile cut points a
//! feature). It is not bit-identical to XGBoost's trees and does not need to be: a challenger is
//! only ever promoted on its own measured results (`crate::ai::nightly`), never on its lineage.

/// Hyperparameters ([`Params::finalist`] = the b-good-2 finalist's).
#[derive(Clone, Debug)]
pub struct Params {
    pub depth: usize,
    pub rounds: usize,
    pub eta: f64,
    pub subsample: f64,
    pub colsample: f64,
    pub min_child_weight: f64,
    pub lambda: f64,
    pub seed: u64,
    pub threads: usize,
}

impl Params {
    pub fn finalist() -> Params {
        Params {
            depth: 6,
            rounds: 300,
            eta: 0.05,
            subsample: 0.8,
            colsample: 0.8,
            min_child_weight: 20.0,
            lambda: 1.0,
            seed: 20261216,
            threads: 2,
        }
    }
}

/// One exported node: `left == -1` is a leaf whose value is `cond`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeOut {
    pub left: i32,
    pub right: i32,
    pub feat: u16,
    pub cond: f32,
    pub default_left: bool,
}

/// A fitted ensemble.
#[derive(Clone, Debug)]
pub struct Fitted {
    pub base_margin: f32,
    pub trees: Vec<Vec<NodeOut>>,
}

const MISSING: u8 = 255;
const MAX_CUTS: usize = 254;

/// xorshift64*: deterministic, dependency-free.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Quantile cut points of one feature (sorted, unique, at most [`MAX_CUTS`]).
fn cuts_of(vals: &mut Vec<f32>) -> Vec<f32> {
    vals.retain(|v| !v.is_nan());
    if vals.is_empty() {
        return Vec::new();
    }
    vals.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
    let mut out: Vec<f32> = Vec::new();
    let n = vals.len();
    for k in 1..=MAX_CUTS {
        let v = vals[(k * n / (MAX_CUTS + 1)).min(n - 1)];
        // A cut c sends x < c left; the smallest value as a cut would split nothing.
        if v > vals[0] && out.last().is_none_or(|l| *l < v) {
            out.push(v);
        }
    }
    out
}

fn bin_of(cuts: &[f32], x: f32) -> u8 {
    if x.is_nan() {
        MISSING
    } else {
        cuts.partition_point(|c| *c <= x) as u8
    }
}

struct Split {
    gain: f64,
    feat: usize,
    /// Bins `<= bin` go left (`x < cuts[bin]`).
    bin: u8,
    default_left: bool,
}

fn leaf_w(g: f64, h: f64, lambda: f64) -> f64 {
    -g / (h + lambda)
}

fn score(g: f64, h: f64, lambda: f64) -> f64 {
    g * g / (h + lambda)
}

/// Fits on `x` (row-major, `n × nf`, NaN = missing) and labels `y` (0/1).
pub fn train(x: &[f32], y: &[u8], nf: usize, p: &Params) -> Fitted {
    let n = y.len();
    assert_eq!(x.len(), n * nf, "rows × features");
    assert!(n > 0 && nf > 0 && nf <= u16::MAX as usize);
    let mut rng = Rng(p.seed | 1);
    // Cut points from at most 200k rows.
    let step = (n / 200_000).max(1);
    let cuts: Vec<Vec<f32>> = (0..nf)
        .map(|f| {
            let mut v: Vec<f32> = (0..n).step_by(step).map(|i| x[i * nf + f]).collect();
            cuts_of(&mut v)
        })
        .collect();
    // Column-major bins.
    let bins: Vec<Vec<u8>> = (0..nf)
        .map(|f| (0..n).map(|i| bin_of(&cuts[f], x[i * nf + f])).collect())
        .collect();
    let pos = y.iter().filter(|v| **v != 0).count() as f64;
    let mean = (pos / n as f64).clamp(1e-6, 1.0 - 1e-6);
    let base = (mean / (1.0 - mean)).ln() as f32;
    let mut margin = vec![base as f64; n];
    let mut trees = Vec::with_capacity(p.rounds);
    let threads = p.threads.max(1);
    let mut g = vec![0f64; n];
    let mut h = vec![0f64; n];
    for _ in 0..p.rounds {
        for i in 0..n {
            let pr = 1.0 / (1.0 + (-margin[i]).exp());
            g[i] = pr - y[i] as f64;
            h[i] = (pr * (1.0 - pr)).max(1e-16);
        }
        let rows: Vec<u32> = (0..n as u32).filter(|_| rng.unit() < p.subsample).collect();
        let mut feats: Vec<usize> = (0..nf).filter(|_| rng.unit() < p.colsample).collect();
        if feats.is_empty() {
            feats.push((rng.next() % nf as u64) as usize);
        }
        // Grown tree: training-time splits (feat, bin, default_left) and export nodes.
        let mut nodes: Vec<NodeOut> = Vec::new();
        let mut tsplit: Vec<Option<(usize, u8, bool)>> = Vec::new();
        let mut leafv: Vec<f64> = Vec::new();
        nodes.push(NodeOut {
            left: -1,
            right: -1,
            feat: 0,
            cond: 0.0,
            default_left: true,
        });
        tsplit.push(None);
        leafv.push(0.0);
        let mut level: Vec<(usize, Vec<u32>)> = vec![(0, rows)];
        for d in 0..=p.depth {
            let mut next = Vec::new();
            for (id, rs) in level {
                let (gs, hs) = rs.iter().fold((0.0, 0.0), |(a, b), &i| {
                    (a + g[i as usize], b + h[i as usize])
                });
                let best = if d < p.depth && hs >= 2.0 * p.min_child_weight {
                    best_split(&rs, &feats, &bins, &cuts, &g, &h, gs, hs, p, threads)
                } else {
                    None
                };
                match best {
                    Some(s) => {
                        let (l, r) = (nodes.len(), nodes.len() + 1);
                        nodes[id] = NodeOut {
                            left: l as i32,
                            right: r as i32,
                            feat: s.feat as u16,
                            cond: cuts[s.feat][s.bin as usize],
                            default_left: s.default_left,
                        };
                        tsplit[id] = Some((s.feat, s.bin, s.default_left));
                        for _ in 0..2 {
                            nodes.push(NodeOut {
                                left: -1,
                                right: -1,
                                feat: 0,
                                cond: 0.0,
                                default_left: true,
                            });
                            tsplit.push(None);
                            leafv.push(0.0);
                        }
                        let col = &bins[s.feat];
                        let (mut lr, mut rr) = (Vec::new(), Vec::new());
                        for &i in &rs {
                            let b = col[i as usize];
                            let left = if b == MISSING {
                                s.default_left
                            } else {
                                b <= s.bin
                            };
                            if left { lr.push(i) } else { rr.push(i) }
                        }
                        next.push((l, lr));
                        next.push((r, rr));
                    }
                    None => {
                        let w = leaf_w(gs, hs, p.lambda) * p.eta;
                        let w32 = w as f32;
                        nodes[id].cond = w32;
                        leafv[id] = w32 as f64;
                    }
                }
            }
            level = next;
            if level.is_empty() {
                break;
            }
        }
        // Every training row (sampled or not) moves by its leaf.
        for (i, m) in margin.iter_mut().enumerate() {
            let mut k = 0usize;
            while let Some((f, b, dl)) = tsplit[k] {
                let v = bins[f][i];
                let left = if v == MISSING { dl } else { v <= b };
                k = if left { nodes[k].left } else { nodes[k].right } as usize;
            }
            *m += leafv[k];
        }
        trees.push(nodes);
    }
    Fitted {
        base_margin: base,
        trees,
    }
}

#[allow(clippy::too_many_arguments)]
fn best_split(
    rs: &[u32],
    feats: &[usize],
    bins: &[Vec<u8>],
    cuts: &[Vec<f32>],
    g: &[f64],
    h: &[f64],
    gs: f64,
    hs: f64,
    p: &Params,
    threads: usize,
) -> Option<Split> {
    let parent = score(gs, hs, p.lambda);
    let one = |f: usize| -> Option<Split> {
        let nc = cuts[f].len();
        if nc == 0 {
            return None;
        }
        let mut hg = [0f64; 256];
        let mut hh = [0f64; 256];
        let col = &bins[f];
        for &i in rs {
            let b = col[i as usize] as usize;
            hg[b] += g[i as usize];
            hh[b] += h[i as usize];
        }
        let (mg, mh) = (hg[MISSING as usize], hh[MISSING as usize]);
        let mut best: Option<Split> = None;
        let (mut lg, mut lh) = (0.0, 0.0);
        // Left = bins 0..=b; b = nc would put every present value left (no split).
        for b in 0..nc {
            lg += hg[b];
            lh += hh[b];
            for dl in [true, false] {
                let (gl, hl) = if dl { (lg + mg, lh + mh) } else { (lg, lh) };
                let (gr, hr) = (gs - gl, hs - hl);
                if hl < p.min_child_weight || hr < p.min_child_weight {
                    continue;
                }
                let gain = score(gl, hl, p.lambda) + score(gr, hr, p.lambda) - parent;
                if gain > 1e-9 && best.as_ref().is_none_or(|s| gain > s.gain) {
                    best = Some(Split {
                        gain,
                        feat: f,
                        bin: b as u8,
                        default_left: dl,
                    });
                }
            }
        }
        best
    };
    let pick = |a: Option<Split>, b: Option<Split>| match (a, b) {
        (Some(a), Some(b)) => Some(
            if b.gain > a.gain || (b.gain == a.gain && b.feat < a.feat) {
                b
            } else {
                a
            },
        ),
        (a, None) => a,
        (None, b) => b,
    };
    if threads <= 1 || rs.len() < 20_000 {
        return feats.iter().map(|&f| one(f)).fold(None, pick);
    }
    let chunk = feats.len().div_ceil(threads);
    std::thread::scope(|sc| {
        let hs: Vec<_> = feats
            .chunks(chunk)
            .map(|fs| sc.spawn(move || fs.iter().map(|&f| one(f)).fold(None, pick)))
            .collect();
        hs.into_iter()
            .map(|j| j.join().expect("split thread"))
            .fold(None, pick)
    })
}

/// The smallest float32 margin whose float32 sigmoid ([`crate::bgood::XgbModel::prob`]) is
/// `>= theta`: the decision threshold the server compares margins with.
pub fn theta_margin(theta: f64) -> f32 {
    let t = theta.clamp(1e-6, 1.0 - 1e-6);
    let mut m = (t / (1.0 - t)).ln() as f32;
    let up = |v: f32| {
        f32::from_bits(if v >= 0.0 {
            v.to_bits() + 1
        } else {
            v.to_bits() - 1
        })
    };
    let down = |v: f32| {
        f32::from_bits(if v > 0.0 {
            v.to_bits() - 1
        } else if v == 0.0 {
            (-0.0f32).to_bits() + 1
        } else {
            v.to_bits() + 1
        })
    };
    let ok = |v: f32| crate::bgood::XgbModel::prob(v) as f64 >= theta;
    while !ok(m) {
        m = up(m);
    }
    loop {
        let d = down(m);
        if ok(d) { m = d } else { break }
    }
    m
}

/// The b-good text model (`bgood-xgb 1`, `crate::bgood::xgb`), ready for `XgbModel::parse`.
pub fn to_text(
    name: &str,
    version_sha: &str,
    features: &[&str],
    fit: &Fitted,
    theta: f64,
) -> String {
    use sha2::{Digest, Sha256};
    let mut body = String::new();
    body.push_str(&format!("trees {}\n", fit.trees.len()));
    for t in &fit.trees {
        body.push_str(&format!("tree {}\n", t.len()));
        for n in t {
            body.push_str(&format!(
                "{} {} {} {} {}\n",
                n.left, n.right, n.feat, n.cond, n.default_left as u8
            ));
        }
    }
    let model_sha: String = Sha256::digest(body.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!(
        "bgood-xgb 1\nname {name}\nfinalist_sha256 {version_sha}\nmodel_sha256 {model_sha}\nfeatures {} {}\nbase_margin {}\ntheta {}\ntheta_margin {}\n{body}",
        features.len(),
        features.join(" "),
        fit.base_margin,
        theta,
        theta_margin(theta),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bgood::XgbModel;

    /// A learnable synthetic problem: y depends on two of five features, one with missing values.
    fn data(n: usize, seed: u64) -> (Vec<f32>, Vec<u8>) {
        let mut r = Rng(seed);
        let mut x = Vec::with_capacity(n * 5);
        let mut y = Vec::with_capacity(n);
        for _ in 0..n {
            let a = r.unit() as f32;
            let b = if r.unit() < 0.2 {
                f32::NAN
            } else {
                r.unit() as f32
            };
            let row = [a, b, r.unit() as f32, r.unit() as f32, r.unit() as f32];
            let z = 4.0 * (a - 0.5) + if b.is_nan() { 1.0 } else { 3.0 * (b - 0.5) };
            let pr = 1.0 / (1.0 + (-z as f64).exp());
            y.push((r.unit() < pr) as u8);
            x.extend_from_slice(&row);
        }
        (x, y)
    }

    fn auc(s: &[f32], y: &[u8]) -> f64 {
        let mut o: Vec<usize> = (0..s.len()).collect();
        o.sort_by(|a, b| s[*a].partial_cmp(&s[*b]).unwrap());
        let (mut rank_sum, mut np) = (0.0, 0.0);
        for (r, &i) in o.iter().enumerate() {
            if y[i] == 1 {
                rank_sum += (r + 1) as f64;
                np += 1.0;
            }
        }
        let nn = s.len() as f64 - np;
        (rank_sum - np * (np + 1.0) / 2.0) / (np * nn)
    }

    #[test]
    fn learns_exports_and_the_server_evaluator_agrees() {
        let (x, y) = data(20_000, 7);
        let p = Params {
            rounds: 60,
            threads: 2,
            ..Params::finalist()
        };
        let fit = train(&x, &y, 5, &p);
        let txt = to_text("t", "ab", &["a", "b", "c", "d", "e"], &fit, 0.5);
        let m = XgbModel::parse(&txt).expect("parses");
        let (xt, yt) = data(10_000, 99);
        let s: Vec<f32> = xt.chunks(5).map(|r| m.margin(r)).collect();
        let a = auc(&s, &yt);
        assert!(a > 0.75, "auc {a}");
        // The theta boundary is exact.
        assert!(m.passes(m.theta_margin));
        assert!(XgbModel::prob(m.theta_margin) as f64 >= 0.5);
    }

    #[test]
    fn deterministic() {
        let (x, y) = data(5_000, 3);
        let p = Params {
            rounds: 10,
            threads: 2,
            ..Params::finalist()
        };
        let a = train(&x, &y, 5, &p);
        let b = train(&x, &y, 5, &p);
        assert_eq!(a.trees, b.trees);
    }

    #[test]
    fn theta_margin_reproduces_the_finalists() {
        for txt in [
            include_str!("../bgood/b-good-1.xgb.txt"),
            include_str!("../bgood/b-good-2.xgb.txt"),
        ] {
            let m = XgbModel::parse(txt).unwrap();
            assert_eq!(
                theta_margin(m.theta).to_bits(),
                m.theta_margin.to_bits(),
                "{}",
                m.name
            );
        }
    }

    #[test]
    fn theta_margin_is_the_smallest() {
        for t in [0.1, 0.39656779170036316, 0.5, 0.8] {
            let m = theta_margin(t);
            assert!(XgbModel::prob(m) as f64 >= t);
            let below = f32::from_bits(if m < 0.0 {
                m.to_bits() + 1
            } else {
                m.to_bits() - 1
            });
            assert!((XgbModel::prob(below) as f64) < t, "{t}");
        }
    }
}
