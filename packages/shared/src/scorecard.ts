// The daily scorecard (GET /api/scorecard?days=N; written nightly by the maintainer,
// crates/market-providers/src/import/scorecard.rs): per alert kind, how many fired, how many
// reached a phone or a desk and why the rest were held, how many followed through (+10% before
// −5% within 30 minutes of the alert price), how big the move was, how fast the push was and how
// late in the hour's move the alert came. Shared by the web and phone views (Insights › Scorecard).

export interface ScorecardTally {
  fired: number;
  /** Fired alerts with prints after them; the rest (a halt, a gap in the tape) cannot be scored. */
  scored: number;
  follow_through: number;
  stopped: number;
}

export interface ScorecardKind extends ScorecardTally {
  kind: string;
  /** follow_through / scored; null when nothing was scored. */
  rate: number | null;
  /** Decisions per path: "sent", a hold code, or "unknown" (no ledger line for it). */
  phone: Record<string, number>;
  desk: Record<string, number>;
  median_gain_pct: number | null;
  median_drawdown_pct: number | null;
  median_latency_ms: number | null;
  /** Share (0–1) of the hour's move already behind the alert. */
  median_share_before: number | null;
  segments: Record<string, ScorecardTally>;
  /** Alerts that fired on a trade-report batch (FINRA TRF opening reports). */
  batch: ScorecardTally;
}

export interface ScorecardDay {
  date: string;
  computed_at: string;
  rule: { target_pct: number; stop_pct: number; window_min: number };
  kinds: ScorecardKind[];
}

export type SetupVerdict = "proven" | "unproven" | "losing";

/**
 * A kind's record after costs over every scored day (crates/market-providers/src/backtest.rs:
 * bought 5 s after the alert, +10% / −5% / 30 minutes, minus the spread). The server judges; the
 * clients only draw it.
 */
export interface SetupEvidence {
  verdict: SetupVerdict;
  trades: number;
  days: number;
  wins: number;
  /** Average per trade after / before the spread, percent. */
  net_pct: number | null;
  gross_pct: number | null;
  /** The 99% interval on net_pct. */
  low_pct: number | null;
  high_pct: number | null;
  no_quote: number;
  no_entry: number;
  /** Progress toward "proven": only days no rule had seen when it was chosen. */
  forward_trades: number;
  forward_days: number;
  need_trades: number;
  need_days: number;
}

const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
const numOrNull = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const counts = (v: unknown): Record<string, number> => {
  const out: Record<string, number> = {};
  if (isObj(v)) for (const [k, n] of Object.entries(v)) if (typeof n === "number" && Number.isFinite(n)) out[k] = n;
  return out;
};
const tally = (v: unknown): ScorecardTally => {
  const o = isObj(v) ? v : {};
  return { fired: num(o.fired), scored: num(o.scored), follow_through: num(o.follow_through), stopped: num(o.stopped) };
};

/** The API body → its days, newest first. Malformed days and kinds are dropped, never guessed. */
export function parseScorecard(body: unknown): ScorecardDay[] {
  if (!isObj(body) || !Array.isArray(body.days)) return [];
  const out: ScorecardDay[] = [];
  for (const d of body.days) {
    if (!isObj(d) || typeof d.date !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(d.date) || !Array.isArray(d.kinds)) continue;
    const r = isObj(d.rule) ? d.rule : {};
    const kinds: ScorecardKind[] = [];
    for (const k of d.kinds) {
      if (!isObj(k) || typeof k.kind !== "string") continue;
      const segments: Record<string, ScorecardTally> = {};
      if (isObj(k.segments)) for (const [s, t] of Object.entries(k.segments)) segments[s] = tally(t);
      kinds.push({
        kind: k.kind,
        ...tally(k),
        rate: numOrNull(k.rate),
        phone: counts(k.phone),
        desk: counts(k.desk),
        median_gain_pct: numOrNull(k.median_gain_pct),
        median_drawdown_pct: numOrNull(k.median_drawdown_pct),
        median_latency_ms: numOrNull(k.median_latency_ms),
        median_share_before: numOrNull(k.median_share_before),
        segments,
        batch: tally(k.batch),
      });
    }
    out.push({ date: d.date, computed_at: typeof d.computed_at === "string" ? d.computed_at : "", rule: { target_pct: num(r.target_pct) || 10, stop_pct: num(r.stop_pct) || 5, window_min: num(r.window_min) || 30 }, kinds });
  }
  return out.sort((a, b) => (a.date < b.date ? 1 : a.date > b.date ? -1 : 0));
}

/** The API body → each kind's record. An unknown verdict or a missing one drops the entry: never a guess. */
export function parseEvidence(body: unknown): Record<string, SetupEvidence> {
  const out: Record<string, SetupEvidence> = {};
  if (!isObj(body) || !isObj(body.evidence)) return out;
  for (const [kind, e] of Object.entries(body.evidence)) {
    if (!isObj(e) || (e.verdict !== "proven" && e.verdict !== "unproven" && e.verdict !== "losing")) continue;
    out[kind] = {
      verdict: e.verdict,
      trades: num(e.trades),
      days: num(e.days),
      wins: num(e.wins),
      net_pct: numOrNull(e.net_pct),
      gross_pct: numOrNull(e.gross_pct),
      low_pct: numOrNull(e.low_pct),
      high_pct: numOrNull(e.high_pct),
      no_quote: num(e.no_quote),
      no_entry: num(e.no_entry),
      forward_trades: num(e.forward_trades),
      forward_days: num(e.forward_days),
      need_trades: num(e.need_trades),
      need_days: num(e.need_days),
    };
  }
  return out;
}

export const VERDICT_LABEL: Readonly<Record<SetupVerdict, string>> = { proven: "Proven", unproven: "Not proven", losing: "Loses money" };

/** "+1.2%" / "−3.4%" / "—", always signed: a result after costs is a direction first. */
export const netPct = (v: number | null): string => (v === null ? "—" : `${v >= 0 ? "+" : "−"}${Math.abs(v).toFixed(1)}%`);

/** What the verdict rests on, one plain sentence (the web's tooltip, the phone's detail). */
export function evidenceText(e: SetupEvidence): string {
  if (e.trades === 0) return "No trade had a price quote yet, so there is no result after costs.";
  const range = e.low_pct === null || e.high_pct === null ? "" : `, most likely between ${netPct(e.low_pct)} and ${netPct(e.high_pct)}`;
  const base = `${netPct(e.net_pct)} per trade after the spread (${netPct(e.gross_pct)} before it)${range}. ${e.trades} trades on ${e.days} ${e.days === 1 ? "day" : "days"}, ${pct(e.wins / e.trades)} made money.`;
  if (e.verdict !== "unproven") return base;
  return `${base} To be proven it must make money on new days: ${Math.min(e.forward_trades, e.need_trades)} of ${e.need_trades} trades, ${Math.min(e.forward_days, e.need_days)} of ${e.need_days} days so far.`;
}

/**
 * Where a record sits on a bar with zero in the middle, 0–1 left to right, on one scale for every
 * kind (±`span` percent) so cards compare at a glance. Null when there is no interval to draw.
 */
export function evidenceBar(e: SetupEvidence, span = 8): { low: number; mid: number; high: number } | null {
  if (e.low_pct === null || e.high_pct === null || e.net_pct === null) return null;
  const at = (v: number) => Math.min(1, Math.max(0, 0.5 + v / (2 * span)));
  return { low: at(e.low_pct), mid: at(e.net_pct), high: at(e.high_pct) };
}

/** Display names and order: the Runners paths first (best evidence first), then the follow-ups. */
export const SCORECARD_KINDS: readonly { kind: string; label: string }[] = [
  { kind: "dip-1", label: "First dip (Opportunities)" },
  { kind: "runners.burst", label: "Buying burst" },
  { kind: "runners.run", label: "Run +20%" },
  { kind: "runners.fast", label: "Fast move" },
  { kind: "runners.running", label: "Running" },
  { kind: "runners.new", label: "R2 flag" },
  { kind: "runners.pullback.setup", label: "Pullback setting up" },
  { kind: "runners.pullback.crossing", label: "Pullback crossing" },
  { kind: "ross.crossing", label: "Ross crossing" },
  { kind: "signals.crossing", label: "Signals crossing" },
  { kind: "ross.trigger", label: "Ross at trigger" },
  { kind: "signals.trigger", label: "Signals at trigger" },
  { kind: "runners.shelf", label: "Volume shelf" },
  { kind: "runners.followup", label: "Follow-up" },
  { kind: "runners.breakout", label: "Breakout" },
  { kind: "halt.watch", label: "Halt watcher" },
];

export const SCORECARD_SEGMENTS: readonly { id: string; label: string }[] = [
  { id: "open_print", label: "04:00–04:02" },
  { id: "pre", label: "Pre-market" },
  { id: "mkt_open", label: "9:30–10:00" },
  { id: "rth", label: "Regular" },
  { id: "after", label: "After hours" },
];

/** Readable hold codes (the ledger's limit names). */
export const HOLD_LABELS: Readonly<Record<string, string>> = {
  sent: "sent",
  symbol_limit: "held: same stock just notified",
  quiet_hours: "held: quiet hours",
  stale: "held: too old",
  duplicate: "held: already sent",
  merged: "held: merged into an earlier alert",
  repeat: "held: repeat (hide repeat alerts)",
  switched_off: "held: detector switched off",
  fund: "held: a fund, not a stock",
  wide_spread: "held: spread of 5% or more",
  no_device: "no device wanted it",
  unknown: "not in the ledger",
};

export interface ScorecardRow {
  kind: string;
  label: string;
  /** The latest scored day's line for this kind (null: it did not fire that day). */
  latest: ScorecardKind | null;
  /** Follow-through rate per day, oldest → newest, null on days it did not fire or was unscored. */
  trend: (number | null)[];
  /** Pooled over every day shown: follow-through / scored. */
  pooled: { scored: number; follow_through: number; rate: number | null };
  /** The record after costs; null from a server older than it. */
  evidence: SetupEvidence | null;
}

/** One row per kind that fired on any day shown, in [`SCORECARD_KINDS`] order (unknown kinds last). */
export function scorecardRows(days: readonly ScorecardDay[], evidence: Readonly<Record<string, SetupEvidence>> = {}): ScorecardRow[] {
  const oldestFirst = [...days].reverse();
  const latest = days[0];
  const seen = new Set<string>();
  for (const d of days) for (const k of d.kinds) seen.add(k.kind);
  const order = [...SCORECARD_KINDS.map((k) => k.kind), ...[...seen].filter((k) => !SCORECARD_KINDS.some((x) => x.kind === k)).sort()];
  return order
    .filter((kind) => seen.has(kind))
    .map((kind) => {
      let scored = 0;
      let follow = 0;
      const trend = oldestFirst.map((d) => {
        const k = d.kinds.find((x) => x.kind === kind);
        if (!k) return null;
        scored += k.scored;
        follow += k.follow_through;
        return k.rate;
      });
      return {
        kind,
        label: SCORECARD_KINDS.find((x) => x.kind === kind)?.label ?? kind,
        latest: latest?.kinds.find((x) => x.kind === kind) ?? null,
        trend,
        pooled: { scored, follow_through: follow, rate: scored > 0 ? follow / scored : null },
        evidence: evidence[kind] ?? null,
      };
    });
}

/** "42%" (whole percent), or "—". */
export const pct = (v: number | null | undefined): string => (v === null || v === undefined ? "—" : `${Math.round(v * 100)}%`);
