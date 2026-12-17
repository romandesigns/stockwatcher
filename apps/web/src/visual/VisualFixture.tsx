import { StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist-mono";
import "../index.css";
import { TooltipProvider } from "@stockwatcher/chart-web/ui";
import {
  alertLastPrice,
  alertRowGlyphs,
  detectionSnapshotView,
  EMPTY_DETECTION,
  EMPTY_MOVERS,
  rossDemoPanel,
  type AlertEventWire,
  type AlertsStatusWire,
  type BurstOutcomeWire,
  type DetectionCoreEpisode,
  type DetectionMessage,
  type DetectionState,
  type FavoritesState,
  type MoverRowWire,
  type MoversState,
  type PressureCard,
  type RocketPanelWire,
  type RocketState,

} from "@stockwatcher/shared";
import type { RossDemoState } from "../feed/useRossState.ts";
import { MoversPanelView } from "../dashboard/MoversPanel.tsx";
import { RocketPanelView } from "../dashboard/RocketPanel.tsx";
import { HaltWatcherView } from "../dashboard/HaltWatcher.tsx";
import { RossPanelView } from "../dashboard/RossPanel.tsx";
import { DetectionPanelView } from "../dashboard/DetectionPanel.tsx";
import { FavoritesPanelView } from "../favorites/FavoritesPanel.tsx";
import { ActivityRow, AlertRow } from "../alerts/rows.tsx";
import { CandleChart } from "@stockwatcher/chart-web";
import type { Candle, ChartLevels, EventMarker, LevelOddsTable, LuldPoint } from "@stockwatcher/chart-core";

// DEV ONLY (visual.html): all eight panels' visual rows on fixture data, for screenshots at every
// width and in both themes. `?theme=light` sets the light theme (once the theme work is on this
// branch; until then the page draws dark either way). Fixtures follow the panels' own tests and
// the approved canvas (outputs/stockwatcher-visual/canvas). No server, no socket.

const params = new URLSearchParams(location.search);
const theme = params.get("theme") === "light" ? "light" : "dark";
document.documentElement.dataset.theme = theme;
document.documentElement.classList.toggle("dark", theme === "dark");
document.documentElement.classList.toggle("light", theme === "light");

const T = Date.now();
const NOW_NS = T * 1_000_000;
const MIN = 60_000;
const MIN_NS = 60_000_000_000;
const pick = (s: string) => console.info("pick", s);

// ---------------------------------------------------------------- movers
const mover = (symbol: string, price: number, chg: number, dv: number, extra: Partial<MoverRowWire> = {}): MoverRowWire => ({ symbol, price: price * 1_000_000, ref: price * 1_000_000, chg, dv, volume: Math.round(dv / price), trades: 500, ...extra });
const GAINERS = [mover("KLMN", 3.12, 182.4, 61_000_000), mover("ABVX", 0.4821, 64.2, 12_400_000), mover("ROCK", 1.4, 40, 3_100_000, { halted: true }), mover("TINY", 6.85, 18.3, 410_000), mover("SLOW", 12.4, 4.1, 180_000)];
const BULL = [mover("HOTL", 10.2, 8.4, 9_000_000), GAINERS[0]!, GAINERS[1]!];
const BEAR = [mover("DUMP", 2.02, -20.4, 5_000_000), mover("SINK", 0.9, -6.2, 1_200_000)];
const moversState = (): MoversState => {
  const all = [...GAINERS, ...BULL, ...BEAR];
  return { ...EMPTY_MOVERS, gainers: GAINERS.map((r) => r.symbol), bull: BULL.map((r) => r.symbol), bear: BEAR.map((r) => r.symbol), rows: new Map(all.map((r) => [r.symbol, r])), t: T, connected: true, sessions: SESSIONS };
};
/** The day's sessions with pre-market live, so the Top Gainers session picker shows its green dot. */
const SESSIONS: MoversState["sessions"] = {
  date: "2026-12-08",
  live: "pre",
  list: [
    { session: "overnight", range: "20:00–04:00", state: "closed" },
    { session: "pre", range: "04:00–09:30", state: "live" },
    { session: "regular", range: "09:30–16:00", state: "upcoming" },
    { session: "after", range: "16:00–20:00", state: "upcoming" },
  ],
};

// ---------------------------------------------------------------- Runners
const pendingOutcome = { state: "pending", gain: null, drawdown: null, partial: false } as const;
const burstOutcome: BurstOutcomeWire = { state: "pending", c10: false, c20: false, c30: false, stopped: false, mfe: null, mae: null, settled: false };
const burstRow = (id: string, s: string, at: number, o: Partial<BurstOutcomeWire> = {}): RocketPanelWire["rows"][number] => ({
  id,
  s,
  kind: "burst",
  at,
  p: 2,
  last: 2.1,
  pc: 1.5,
  score: 0.61,
  reasons: ["$ rate 6.4× base", "12 new highs in 15 s"],
  outcome: pendingOutcome,
  // As the server stamps them (clock.v1): the live burst is lit, settled ones are not.
  fresh: false,
  burst_live: o.state === undefined,
  flame: { lit: o.state === undefined, until_ns: (at + 5 * MIN) * 1e6 },
  from_flag_pct: 12.4,
  burst: { start: at - 6 * MIN, start_price: 1.7, gain_pct: 18, move_pct: 4.2, rate_x: 6.4, new_highs: 12, sweeps: 3, buy_pct: 88, outcome: { ...burstOutcome, ...o } },
});
// Layer 2's tape and Layer 1's trend (crates/server/src/tape.rs): one of each strength.
const BUCKETS: [number, number][] = [[0.3, 0.1], [0.5, 0.2], [0.4, 0.3], [0.8, 0.2], [1, 0.3], [0.7, 0.1]];
const TAPE_STRONG = { strength: "strong", leans: 3, at_ask: 0.72, at_bid: 0.12, book: 2.4, rate: 9.3, rate_x: 3.4, speed: 3, trades: 279, buckets: BUCKETS, window_s: 30 } as const;
const TAPE_MIXED = { strength: "mixed", leans: 2, at_ask: 0.55, at_bid: 0.3, book: 0.8, rate: 4.1, rate_x: 1.7, speed: 2, trades: 123, buckets: BUCKETS, window_s: 30 } as const;
const TAPE_WEAK = { strength: "weak", leans: 1, at_ask: 0.22, at_bid: 0.61, book: 0.5, rate: 1.2, rate_x: 0.8, speed: 1, trades: 36, buckets: BUCKETS.map(([u, d]) => [d, u] as [number, number]), window_s: 30 } as const;
const rocket: RocketState = {
  enabled: true,
  receivedAt: T,
  connected: true,
  panel: {
    t: T,
    enabled: true,
    strategy: { id: "precursors-R2", version: "1", placeholder: false },
    mode: "budget",
    budget: 10,
    threshold: 1.2,
    today: { date: "2026-12-06", alerts: 6, hits: 2, hits30: 1, known: 5, ran_later: 1 },
    days: [],
    burst: { enabled: true, threshold: 0.42, per_day: 20, today: 3, typical: { mfe30_med_pct: 13.4, mae_med_pct: -2.8, cont10_pct: 37, cont20_pct: 23, fires_after_min: [5, 9] } },
    zones: { ROCK: { bands: [], event: { state: "in_shelf", lo: 1.3, hi: 1.38, entry: 1.35, at: T - MIN, resolved: null } } },
    rows: [
      burstRow("b1", "NEWB", T - MIN),
      burstRow("b2", "WINB", T - 25 * MIN, { state: "cont20", c10: true, c20: true, mfe: 22, settled: true }),
      burstRow("b3", "OLDB", T - 40 * MIN, { state: "stopped", stopped: true, settled: true }),
      { id: "f1", s: "FRSH", fresh: true, at: T - 10_000, p: 2, last: 2.1, pc: 2, score: 1.5, reasons: ["volume 8.2× 30-min avg"], outcome: pendingOutcome, state: "building", tape: TAPE_STRONG, trend: { side: "with", ma200: 1.3, vs_ma: 0.62, slope: 0.031 } },
      { id: "f2", s: "BRKO", at: T - 5 * MIN, p: 1, last: 1.2, pc: 1, score: 1, reasons: [], outcome: pendingOutcome, state: "breaking_out", provisional: true, state_since: T - 30_000, from_flag_pct: 20, from_high_pct: 0, move_1m_pct: 3.1, day_line_start: 1, day_line_from: 0, day_line: [1_000_000, 1_050_000, 1_100_000, 1_180_000], tape: TAPE_MIXED, trend: { side: "against", ma200: 2.1, vs_ma: -0.43, slope: -0.022 } },
      { id: "f3", s: "ROCK", at: T - 30 * MIN, p: 1, last: 1.4, pc: 1, score: 2, reasons: ["grinding: 7 higher closes", "near premarket high"], outcome: { state: "rocketed", gain: 34.2, drawdown: -1, partial: false }, state: "watching", tape: TAPE_WEAK, trend: { side: "mixed", ma200: 1.33, vs_ma: 0.05, slope: -0.004 } },
      { id: "f4", s: "PULL", at: T - 9 * MIN, p: 1, last: 1.1, pc: 1, score: 1, reasons: [], outcome: pendingOutcome, state: "pullback", from_high_pct: -4, pullback_depth_pct: 4, levels: { state: "forming", trigger: 1_150_000, invalidation: 1_050_000, meter_milli: 500 } },
      { id: "f5", s: "HLTD", at: T - 12 * MIN, p: 1, last: 1.1, pc: 1, score: 1, reasons: [], outcome: pendingOutcome, state: "halted" },
      { id: "f6", s: "WAIT", at: T - 50 * MIN, p: 1, last: 1, pc: 1, score: 1, reasons: [], outcome: { state: "faded", gain: 2, drawdown: -3, partial: false, gain_2h: 43.4 }, state: "watching" },
    ],
  } as RocketPanelWire,
};

// ---------------------------------------------------------------- Halt watcher
const card = (symbol: string, patch: Partial<PressureCard>): PressureCard => ({ symbol, price: 3.1, changePct: 24, risk: 70, side: "bull", rise: 18, riseSecs: 30, band: 3.3, toBand: 1.2, pressure: 80, buyShare: 0.8, pace: 3, ...patch });
const HALT_BOARD: PressureCard[] = [
  card("HALT", { risk: 100, halt: { start: T - 2 * MIN, reason: "LUDP" } as PressureCard["halt"] }),
  card("NEAR", { risk: 86, toBand: 0.6, rise: 40, toBandSecs: 45 }),
  card("WARM", { risk: 58, toBand: 3.4, rise: 9, price: 0.8421, changePct: 61.3 }),
  card("DOWN", { risk: 44, side: "bear", changePct: -18.2, buyShare: 0.22, toBand: 2.2, rise: 12 }),
];

// ---------------------------------------------------------------- Ross
const ross: RossDemoState = { enabled: true, connected: true, readiness: null, panel: rossDemoPanel(NOW_NS), demo: true };

// ---------------------------------------------------------------- Signals
const episode = (symbol: string, state: string, patch: Partial<DetectionCoreEpisode> = {}, near: boolean | null = null): DetectionCoreEpisode => {
  const id = `live/${symbol}/micro/1`;
  return {
    episode_id: id, family: "micro_pullback", variant: "micro_pullback_v0", policy: "detection-v2@fixture", symbol, instrument: symbol, trading_date: "2026-12-06", segment: "2026-12-06/regular", state, default_visible: true,
    first_detected_at: NOW_NS - 5 * MIN_NS, first_bar_end: NOW_NS - 5 * MIN_NS, last_material_seq: 1, last_material_at: NOW_NS - 2 * MIN_NS, base_secs: 15, fidelity: "Live", warmup: false, parent_episode_id: null, related_episode_ids: [], context: null,
    levels: [{ level_id: `${id}:trigger`, kind: "trigger", version: 1, price: 3_150_000, known_at: NOW_NS - 4 * MIN_NS, armed_at: NOW_NS - 4 * MIN_NS, formed_from: [1, 2], reason: "impulse_high" }, { level_id: `${id}:invalidation`, kind: "invalidation", version: 1, price: 3_020_000, known_at: NOW_NS - 4 * MIN_NS, armed_at: NOW_NS - 4 * MIN_NS, formed_from: [1, 2], reason: "pullback_low" }],
    anchors: null, recognition: null, checks: [], current: { price: 3_120_000, price_exec: NOW_NS, price_age_ms: 200, stale: false, ...(near === null ? {} : { near_trigger: near }) }, resolution: null, ...patch,
  };
};
const detection = (): DetectionState => {
  const active = [episode("KLMN", "crossing_provisional", { last_material_at: NOW_NS - 10_000_000_000 }), episode("PQRS", "armed", {}, true), episode("XYZA", "pullback_forming"), episode("TUVW", "trigger_observed")];
  const m: DetectionMessage = {
    type: "detection.snapshot", enabled: true, source: "live", runEpoch: "live:1", cursor: 1,
    snapshot: { schema: 1, run_id: "live", source: "live", fidelity: "Live", policy: "detection-v2@fixture", experimental: true, alerts_enabled: false, cursor: 1, bar_end: NOW_NS, cutoff: NOW_NS, as_of: NOW_NS, symbols: active.map((e) => ({ symbol: e.symbol, dominant_episode_id: e.episode_id, active_episode_ids: [e.episode_id], interrupted: null })), active, recent: [], data_status: { global_interruption: null, disabled_reason: null }, telemetry: { transitions_dropped: 0 }, monitored: { symbols_seen: 1284, symbols_today: 1284, symbols_active: active.length, symbols_interrupted: 0 } },
    transitions: [], history: { capacity: 2048, dropped: 0, first_sequence: null, last_sequence: null }, telemetry: { engine: { transitions_dropped: 0, recent_dropped: 0 }, journal_queue_dropped: 0, journal_write_errors: 0 },
    profile: { price_min_micros: 100_000, price_max_micros: 25_000_000, research_min_micros: 150_000, research_max_micros: 25_000_000 }, experimental: true, alertsEnabled: false,
  };
  m.context = { KLMN: { ross_member: true, catalyst: "qualifying", prev_close_micros: 2_253_000, gain_bp: 3848 }, TUVW: { prev_close_micros: 3_400_000, gain_bp: -820 }, PQRS: { prev_close_micros: 2_600_000, gain_bp: 2000 } };
  return { ...EMPTY_DETECTION, enabled: true, connected: true, snapshot: detectionSnapshotView(m), frame: m };
};

// ---------------------------------------------------------------- Favorites
const favorites: FavoritesState = {
  connected: true,
  t: T,
  rows: [
    { symbol: "SMPL", price: 3_450_000, pc: 3_150_000, volume: 1_250_000, high: 3_540_000, pm_high: 3_180_000, day_line: [3_200_000, 3_300_000, 3_250_000, 3_400_000, 3_450_000], runners: { kind: "burst", at: T - 18 * MIN, latest_kind: "burst", latest_at: T - 18 * MIN, entries: 1, state: "running" }, levels: { trigger: 3_420_000, invalidation: 3_210_000 }, pillars: { passes: 5, of: 5, news: "pass", rvol: 7.4, member: true } },
    { symbol: "DROP", price: 1_820_000, pc: 2_050_000, volume: 640_000, high: 2_100_000, day_line: [2_050_000, 1_950_000, 1_820_000] },
    { symbol: "OLD", price: 1_000_000, pc: 1_100_000, stale: true, last_at: T - 6 * MIN, day_line: [1_000_000] },
  ],
} as FavoritesState;

// ---------------------------------------------------------------- Alerts
const rules = [
  { id: "a1", symbol: "KLMN", rule: { kind: "price", dir: "above", price: 3.5 }, fire: "once", sessions: ["pre", "regular", "after"], expiresAt: T + 2 * 24 * 60 * MIN, editedAt: T - 24 * 60 * MIN, createdAt: T - 24 * 60 * MIN, state: { kind: "armed", label: "Armed" } },
  { id: "a2", symbol: "DUMP", rule: { kind: "price", dir: "below", price: 1.95 }, fire: "every", sessions: ["regular", "overnight"], expiresAt: null, editedAt: T, createdAt: T, state: { kind: "cooling", label: "Cooling 4m" } },
  { id: "a3", symbol: "HALT", rule: { kind: "halt" }, fire: "every", sessions: ["regular"], expiresAt: null, editedAt: T, createdAt: T, state: { kind: "fired", label: "Fired 10:42" } },
] as const;
/** alerts.status `last`: the server's last print per alerted symbol (the proximity meter). */
const lastPrices: AlertsStatusWire = { phoneToday: 2, phoneBudget: 20, devices: 1, dropped: 0, last: { KLMN: { price: 3.31, ts: T - 4_000 }, DUMP: { price: 2.04, ts: T - 2_000 } } };
const events: AlertEventWire[] = [
  { id: "e1", alertId: "a1", symbol: "KLMN", kind: "fired", t: T - 3 * MIN, at: T - 3 * MIN, text: "Crossed above 3.50 at 3.51", price: 3.51, app: true, phone: "sent", note: "" },
  { id: "e2", alertId: "a3", symbol: "HALT", kind: "held", t: T - 9 * MIN, at: T - 9 * MIN, text: "Halted · LUDP", app: false, phone: "held", note: "quiet hours" },
] as AlertEventWire[];

function Panel({ id, children, wide = false }: { id: string; children: ReactNode; wide?: boolean }) {
  return (
    <section data-fixture={id} className={wide ? "min-w-0 [grid-column:1/-1]" : "min-w-0"}>
      {children}
    </section>
  );
}

// ---------------------------------------------------------------- Ticker chart (Layer 2 + MA200)
const BAR0 = Math.floor((T - 90 * MIN) / MIN) * MIN;
const BARS: Candle[] = Array.from({ length: 90 }, (_, i) => {
  const base = 1.2 + 0.5 / (1 + Math.exp(-(i - 55) / 6)) + 0.02 * Math.sin(i / 3);
  return { t: BAR0 + i * MIN, o: base - 0.01, h: base + 0.03, l: base - 0.03, c: base + 0.01, v: 20_000 + i * 500, n: 80, final: true } as Candle;
});
const chartMarkers = (ma200: number): EventMarker[] => [
  { kind: "alert", at: BAR0 + 52 * MIN + 20_000, price: 1.42, n: 1, tape: { buckets: TAPE_STRONG.buckets, end: BAR0 + 52 * MIN + 20_000, windowMs: 30_000 }, ma200 },
  { kind: "alert", at: BAR0 + 70 * MIN, price: 1.68, n: 2, tape: { buckets: TAPE_WEAK.buckets, end: BAR0 + 70 * MIN, windowMs: 30_000 } },
];
function TapeChart({ ma200 }: { ma200: number }) {
  return (
    <div className="h-[clamp(240px,42vh,440px)] min-h-0 rounded-2xl bg-card p-3">
      <CandleChart className="h-full" series={{ candles: BARS, gaps: [], profile: null, halts: [] }} timeframe="1m" symbol="ROCK" eventMarkers={chartMarkers(ma200)} initialFocus={{ from: BAR0, to: BAR0 + 90 * MIN }} label="ROCK fixture chart" />
    </div>
  );
}

// ---------------------------------------------------------------- Levels with odds (levels.odds.v1)
// The server's table for a 1-minute chart (crates/server/src/level_odds.rs), as a frame carries it.
const st = (outcome: "reject" | "breakHold", rate: number, random: number, sameKind: number, tests: number) => ({ outcome, rate, random, sameKind, tests });
const ODDS: LevelOddsTable = {
  days: 118,
  from: "2025-10-01",
  to: "2026-03-20",
  levels: {
    luldUp: { grade: "strong", glyph: "bounce", fromBelow: st("reject", 70.8, 39.1, 42.1, 3482), fromAbove: null },
    luldDown: { grade: "strong", glyph: "bounce", fromBelow: null, fromAbove: st("reject", 69.7, 39.8, 43.1, 3117) },
    hvn: { grade: "strong", glyph: "wall", fromBelow: st("breakHold", 3.8, 32.5, 12.8, 125234), fromAbove: st("breakHold", 4.7, 31.9, 12.9, 101634) },
    poc: { grade: "strong", glyph: "wall", fromBelow: st("breakHold", 15.4, 32.1, 20.8, 190631), fromAbove: st("breakHold", 16.6, 31.6, 20.2, 171069) },
    prevClose: { grade: "weak", glyph: null, fromBelow: st("reject", 33.7, 44.3, 38.6, 55211), fromAbove: st("reject", 34.9, 45.2, 42.1, 57963) },
    pmLow: { grade: "weak", glyph: null, fromBelow: st("reject", 36.9, 39.5, 36.8, 40162), fromAbove: st("reject", 36.1, 42.5, 39.5, 47137) },
    pmHigh: { grade: "weak", glyph: null, fromBelow: st("breakHold", 37.1, 34.4, 36.5, 40387), fromAbove: null },
    open: { grade: "weak", glyph: null, fromBelow: null, fromAbove: null },
    orHigh: { grade: "weak", glyph: null, fromBelow: st("reject", 38.9, 41.0, 37.8, 52279), fromAbove: null },
    orLow: { grade: "weak", glyph: null, fromBelow: null, fromAbove: st("reject", 39.6, 43.1, 40.4, 55123) },
  },
};
const LEVELS: ChartLevels = {
  type: "chart.levels",
  symbol: "ROCK",
  timeframe: "1m",
  day: "2026-12-16",
  pmHigh: 1.45,
  pmLow: 1.18,
  hod: 1.74,
  lod: 1.17,
  open: 1.31,
  prevClose: 1.26,
  openingRanges: [],
  walls: [
    { kind: "hvn", lo: 1.19, hi: 1.24 },
    { kind: "poc", lo: 1.21, hi: 1.22 },
    { kind: "hvn", lo: 1.66, hi: 1.7 },
  ],
  odds: ODDS,
};
const LULD: LuldPoint[] = [{ t: BAR0 + 30 * MIN, ref: 1.6, up: 1.84, down: 1.52 }];
function LevelsChart() {
  return (
    <div data-levels-chart className="h-[clamp(260px,48vh,480px)] min-h-0 rounded-2xl bg-card p-3">
      <CandleChart className="h-full" series={{ candles: BARS, gaps: [], profile: null, halts: [], luld: LULD }} serverLevels={LEVELS} timeframe="1m" symbol="ROCK" initialFocus={{ from: BAR0, to: BAR0 + 90 * MIN }} label="ROCK levels fixture chart" />
    </div>
  );
}

function Fixture() {
  if (params.get("only") === "levels") {
    return (
      <main className="p-3">
        <LevelsChart />
      </main>
    );
  }
  return (
    <main className="mx-auto grid max-w-[120rem] grid-cols-[repeat(auto-fill,minmax(min(100%,22rem),1fr))] gap-3 p-3">
      <Panel id="gainers">
        <MoversPanelView kind="gainers" state={moversState()} runners={rocket} onPick={pick} />
      </Panel>
      <Panel id="hot">
        <MoversPanelView kind="hot" state={moversState()} runners={rocket} onPick={pick} />
      </Panel>
      <Panel id="runners">
        <RocketPanelView state={rocket} onPick={pick} />
      </Panel>
      <Panel id="chart" wide>
        <TapeChart ma200={1.5} />
      </Panel>
      <Panel id="levels" wide>
        <LevelsChart />
      </Panel>
      <Panel id="chart-off">
        <TapeChart ma200={0.9} />
      </Panel>
      <Panel id="halt">
        <HaltWatcherView board={HALT_BOARD} status={{ connected: true, asOf: T }} onPick={pick} />
      </Panel>
      <Panel id="ross">
        <RossPanelView state={ross} onPick={pick} runners={rocket} />
      </Panel>
      <Panel id="signals">
        <DetectionPanelView state={detection()} onPick={pick} />
      </Panel>
      <Panel id="favorites">
        <FavoritesPanelView list={["SMPL", "DROP", "OLD"]} state={favorites} onPick={pick} runners={rocket} />
      </Panel>
      <Panel id="alerts">
        <div className="@container/alerts flex flex-col gap-1.5">
          {rules.map((r) => (
            <AlertRow
              key={r.id}
              symbol={r.symbol}
              rule={r.rule.kind === "price" ? `Price crosses ${r.rule.dir} ${r.rule.price.toFixed(2)}` : "Trading halts"}
              meta=""
              glyphs={alertRowGlyphs(r, T, r.expiresAt !== null ? "expires Tue" : null, r.state.kind === "fired" ? null : alertLastPrice(lastPrices, r.symbol))}
              state={r.state}
              actions={[{ label: "Edit", onSelect: () => {} }]}
              onOpenChart={() => pick(r.symbol)}
            />
          ))}
          {events.map((e) => (
            <ActivityRow key={e.id} event={e} onOpenChart={pick} />
          ))}
        </div>
      </Panel>
    </main>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <TooltipProvider>
      <Fixture />
    </TooltipProvider>
  </StrictMode>,
);
