// Merged frames against one frame per print, on the same replay, folded by the real ChartStore.
//
//   bun tools/latency/coalesce-parity.ts --url ws://127.0.0.1:8790/ws --symbols RGTI,SILO,SANA,QBTS \
//     [--timeframe 1m] [--stops 300] [--play-ms 400] [--speed 1]
//
// Same server setup as ws-traffic.ts (replay, paused just before the window). Three clients hold
// the same four charts: per print, `coalesce: 150`, and `coalesce: 150` with `compact`. The
// replay plays for a moment and pauses, `--stops` times; at each pause, once the sockets are
// quiet, the three stores must agree: candles, gaps, halts, bands, profile rows, POC, value area
// and levels exactly, indicators exactly (the compact client's to 7 significant digits, its
// snapshots being rounded), and every trade row received so far, in order. Flush boundaries
// inside a burst are covered by crates/server/tests/market.rs
// `coalesced_frames_fold_to_the_per_print_state`, which needs no clock.

import { ChartStore, parseChartMessage, type ChartMessage, type IndicatorValues, type Timeframe } from "../../packages/chart-core/src/index.ts";

const args = new Map<string, string>();
for (let i = 2; i < process.argv.length; i += 2) args.set(process.argv[i]!.slice(2), process.argv[i + 1]!);
const url = args.get("url") ?? "ws://127.0.0.1:8790/ws";
const symbols = (args.get("symbols") ?? "").split(",").filter(Boolean);
const timeframe = (args.get("timeframe") ?? "1m") as Timeframe;
const stops = Number(args.get("stops") ?? 300);
const playMs = Number(args.get("play-ms") ?? 400);
const speed = Number(args.get("speed") ?? 1);

const INDICATORS = [
  { id: "ema-9", kind: "ema", period: 9 },
  { id: "ema-20", kind: "ema", period: 20 },
  { id: "vwap", kind: "vwap" },
  { id: "macd", kind: "macd", fast: 12, slow: 26, signal: 9 },
];

class Client {
  store = new ChartStore({ maxCandles: 3000 });
  rows = new Map<string, string[]>();
  frames = 0;
  snapshots = 0;
  indicatorSnapshots = 0;
  levels = 0;
  /** How many trade rows each `tape.batch` held, at most. */
  maxBatch = 0;
  lastAt = 0;
  ws: WebSocket;
  constructor(readonly name: string, fields: object) {
    this.ws = new WebSocket(url);
    this.ws.onopen = () => this.send({ type: "hello", client: `parity-${name}`, source: "replay" });
    this.ws.onclose = (e) => this.ws.readyState !== 1 && !finished && fail(`${name} closed ${e.code} ${e.reason}`);
    this.ws.onmessage = (ev) => {
      const raw = ev.data as string;
      const m = JSON.parse(raw);
      if (m.type === "welcome") {
        symbols.forEach((symbol, i) => this.send({ type: "chart.subscribe", id: `d${i}`, symbol, timeframe, profileBin: 0.01, indicators: INDICATORS, rth: false, levels: true, limit: 1500, ...fields }));
      } else if (m.type === "ping") this.send({ type: "pong", ts: m.ts });
      else if (m.type === "error") fail(`${name}: ${raw}`);
      const c = parseChartMessage(raw);
      if (c) this.fold(c);
    };
  }
  send(m: object) {
    this.ws.send(JSON.stringify(m));
  }
  fold(m: ChartMessage) {
    if (m.type === "replay.clock") return void this.store.applyClock(m.clock);
    this.frames++;
    this.lastAt = performance.now();
    const list = (s: string) => this.rows.get(s) ?? this.rows.set(s, []).get(s)!;
    if (m.type === "chart.snapshot") (this.snapshots++, this.store.applySnapshot(m));
    else if (m.type === "chart.update" || m.type === "chart.remove" || m.type === "chart.gap") this.store.applyIncrement(m);
    else if (m.type === "chart.halt" || m.type === "chart.luld") this.store.applySymbolEvent(m);
    else if (m.type === "chart.indicators") (this.indicatorSnapshots++, this.store.applyIndicators(m));
    else if (m.type === "chart.indicator") this.store.applyIndicatorIncrement(m);
    else if (m.type === "chart.levels") (this.levels++, this.store.applyLevels(m));
    else if (m.type === "tape.trade") list(m.symbol).push(JSON.stringify(m));
    else if (m.type === "tape.batch") {
      this.maxBatch = Math.max(this.maxBatch, m.rows.length);
      for (const r of m.rows) list(m.symbol).push(JSON.stringify(r));
    }
  }
}

let finished = false;
function fail(why: string): never {
  console.error("FAIL", why, "snapshots per client:", all.map((c) => c.snapshots).join("/"));
  process.exit(1);
}

/** Equal, or (numbers, `loose`) within half a unit of the 7th significant digit. */
function differs(a: unknown, b: unknown, loose: boolean, path = ""): string | null {
  if (Object.is(a, b)) return null;
  if (typeof a === "number" && typeof b === "number") return loose && Math.abs(a - b) <= 0.5000001 * 10 ** (Math.floor(Math.log10(Math.abs(a))) - 6) ? null : `${path}: ${a} vs ${b}`;
  if (a instanceof Map && b instanceof Map) {
    if (a.size !== b.size) return `${path} size ${a.size} vs ${b.size}`;
    for (const [k, v] of a) {
      const d = differs(v, b.get(k), loose, `${path}[${String(k)}]`);
      if (d) return d;
    }
    return null;
  }
  if (typeof a !== "object" || typeof b !== "object" || !a || !b) return `${path}: ${String(a)} vs ${String(b)}`;
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  for (const k of keys) {
    if (k === "version") continue; // Counts the frames folded: the one thing meant to differ.
    // The twins a compact snapshot leaves out; the ms times they repeat are compared.
    if (loose && (k === "tNs" || k === "endNs")) continue;
    const d = differs((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k], loose, `${path}.${k}`);
    if (d) return d;
  }
  return null;
}

const base = new Client("per-print", {});
const merged = new Client("merged", { coalesce: 150 });
const compact = new Client("compact", { coalesce: 150, compact: true });
const all = [base, merged, compact];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const quiet = async () => {
  do await sleep(50);
  while (performance.now() - Math.max(...all.map((c) => c.lastAt)) < 350);
};

let values = 0;
function compare(stop: number) {
  for (const symbol of symbols) {
    // Faster than 1x a client can fall behind the broadcast and be resynced with a snapshot. The
    // quality counters are a snapshot's alone and the trade list restarts with it, so those two
    // are compared only while neither client was; everything else must agree regardless.
    const resynced = (c: Client) => c.snapshots !== symbols.length || base.snapshots !== symbols.length;
    const of = (c: Client, other = c) => {
      const series = c.store.getSeries(symbol, timeframe);
      return { series: series && resynced(other) ? { ...series, quality: null } : series, levels: c.store.getLevels(symbol, timeframe) };
    };
    const ind = (c: Client): IndicatorValues | undefined => c.store.getIndicators(symbol, timeframe, false);
    if (!of(base).series || !ind(base)) fail(`${symbol}: no data`);
    values += of(base).series!.candles.length;
    for (const c of [merged, compact]) {
      const loose = c === compact;
      const d = differs(of(base, c), of(c), false) ?? null;
      // The candle's own twin is the one field compact may lack.
      const e = d && loose ? differs(of(base, c), of(c), true) : d;
      if (e) fail(`stop ${stop} ${symbol} ${c.name} ${e}`);
      const i = differs(ind(base), ind(c), loose, "indicators");
      if (i) fail(`stop ${stop} ${symbol} ${c.name} ${i}`);
      if (resynced(c)) continue;
      const [x, y] = [base.rows.get(symbol) ?? [], c.rows.get(symbol) ?? []];
      const at = x.length === y.length ? x.findIndex((r, n) => r !== y[n]) : Math.min(x.length, y.length);
      if (at !== -1) fail(`stop ${stop} ${symbol} ${c.name} trade row ${at} of ${x.length}/${y.length}`);
    }
  }
}

while (all.some((c) => c.indicatorSnapshots < symbols.length)) await sleep(50);
await quiet();
compare(0);
const opened = all.map((c) => [c.snapshots, c.indicatorSnapshots]);
base.send({ type: "replay.control", action: "speed", value: speed });
let played = 0;
for (let stop = 1; stop <= stops; stop++) {
  base.send({ type: "replay.control", action: "play" });
  // Uneven on purpose: pauses land anywhere in the 150 ms window.
  const ms = playMs * (0.5 + ((stop * 37) % 100) / 100);
  played += ms;
  await sleep(ms);
  base.send({ type: "replay.control", action: "pause" });
  await sleep(50);
  await quiet();
  compare(stop);
}
finished = true;
console.log(
  JSON.stringify({
    result: "equal at every stop",
    symbols,
    timeframe,
    stops,
    playedSecs: Math.round((played * speed) / 1000),
    candlesCompared: values,
    tradeRows: Object.fromEntries([...base.rows].map(([s, r]) => [s, r.length])),
    frames: Object.fromEntries(all.map((c) => [c.name, c.frames])),
    maxBatch: merged.maxBatch,
    levelsFrames: base.levels,
    snapshotsAfterOpen: Object.fromEntries(all.map((c, i) => [c.name, [c.snapshots - opened[i]![0]!, c.indicatorSnapshots - opened[i]![1]!]])),
  }),
);
process.exit(0);
