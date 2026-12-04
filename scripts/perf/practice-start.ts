// Practice start latency: how long from choosing a day and pressing Play until the replay moves.
//
// Why (owner, 2026-12-03): "every time I select a stock and the date, clicking the play button
// takes a long time for things to start happening." This script does exactly that on a bare
// socket, the same frames the Practice page sends (`chart.subscribe`, `replay.control day`,
// `replay.control play`), and times what comes back:
//
// - `dayAck`:       the day command's first answer (`replay.clock` or the snapshot it resyncs);
// - `rebuildDone`:  the rebuild's closing `replay.clock` (clock at the target, the Resync behind it);
// - `snapshot`:     the chart's `chart.snapshot` after the switch, and its size;
// - `firstMotion`:  the first `replay.clock` whose time is past the start (the clock moving);
// - `firstUpdate`:  the first `chart.update` for the symbol after Play.
//
// Usage: bun scripts/perf/practice-start.ts --base https://host [--token T] --symbol XYZ
//   --day 2026-12-01 [--day ...] [--speed 10] [--timeout 600] [--out report.json] [--restore]
// --scope chart|market first puts the replay in that mode (replay.scope.v1, the quick mode).
// --restore puts the replay back on the day/time/paused state it found (a shared replay).

type Json = Record<string, any>;
const argv = process.argv.slice(2);
const days: string[] = [];
const args = new Map<string, string>();
for (let i = 0; i < argv.length; i++) {
  const k = argv[i]!;
  if (!k.startsWith("--")) continue;
  const v = argv[i + 1] && !argv[i + 1]!.startsWith("--") ? argv[++i]! : "1";
  if (k === "--day") days.push(v);
  else args.set(k.slice(2), v);
}
const base = (args.get("base") ?? "http://127.0.0.1:8797").replace(/\/$/, "");
const token = args.get("token") ?? process.env.STOCKWATCHER_API_TOKEN ?? null;
const symbols = (args.get("symbol") ?? "AAPL").split(",");
const speed = Number(args.get("speed") ?? 10);
const timeoutS = Number(args.get("timeout") ?? 600);
const restore = args.has("restore");
const verbose = args.has("verbose");
const auth = token ? { Authorization: `Bearer ${token}` } : {};

const state0 = (await (await fetch(`${base}/api/replay/state?source=replay`, { headers: auth })).json()) as Json;
const ws = new WebSocket(`${base.replace(/^http/, "ws")}/ws`);
await new Promise((r, j) => {
  ws.addEventListener("open", r);
  ws.addEventListener("error", j);
});
const et = (ms: number) => new Date(ms).toLocaleTimeString("en-US", { timeZone: "America/New_York", hour12: false });
type Seen = { t: number; type: string; bytes: number; m?: Json };
let listeners: Array<(s: Seen) => void> = [];
ws.addEventListener("message", (e) => {
  const s = String(e.data);
  const type = /^\{"type":"([^"]+)"/.exec(s)?.[1] ?? /"type"\s*:\s*"([^"]+)"/.exec(s.slice(0, 300))?.[1] ?? "?";
  if (type === "ping") {
    ws.send(JSON.stringify({ type: "pong", ts: JSON.parse(s).ts }));
    return;
  }
  const seen: Seen = { t: performance.now(), type, bytes: s.length };
  if (type === "replay.clock" || type === "welcome" || type === "chart.snapshot") {
    try {
      seen.m = JSON.parse(s);
    } catch {}
  }
  if (verbose && type !== "quotes.update" && type !== "pressure.update") {
    const c = seen.m?.clock;
    console.error(`${(seen.t / 1000).toFixed(2)}s ${type} ${seen.bytes}B${c ? ` now=${et(c.now)} playing=${c.playing}` : ""}${type === "error" ? ` ${s}` : ""}`);
  }
  for (const l of listeners) l(seen);
});
const send = (m: Json) => ws.send(JSON.stringify(m));
const until = (pred: (s: Seen) => boolean, ms: number) =>
  new Promise<Seen | null>((resolve) => {
    const timer = setTimeout(() => {
      listeners = listeners.filter((l) => l !== fn);
      resolve(null);
    }, ms);
    const fn = (s: Seen) => {
      if (!pred(s)) return;
      clearTimeout(timer);
      listeners = listeners.filter((l) => l !== fn);
      resolve(s);
    };
    listeners.push(fn);
  });
send({ type: "hello", client: "perf-start", source: "replay", ...(token ? { token } : {}) });
await until((s) => s.type === "welcome", 10_000);
if (args.get("scope")) {
  const want = args.get("scope")!;
  send({ type: "replay.control", action: "scope", value: want });
  const ok = await until((s) => s.type === "replay.clock" && (s.m as Json | undefined)?.scope === want, timeoutS * 1000);
  console.log(JSON.stringify({ scope: want, confirmed: !!ok }));
}

const clockOf = (s: Seen) => s.m?.clock as { now: number; playing: boolean; day?: string } | undefined;
const results: Json[] = [];

for (const day of days) {
  for (const symbol of symbols) {
    send({ type: "replay.control", action: "pause" });
    await until((s) => s.type === "replay.clock" && clockOf(s)?.playing === false, 5_000);
    send({ type: "chart.subscribe", symbol, timeframe: "1m", profileBin: 0.01 });
    // In the quick mode a stock outside the scope first gets an empty chart, then the real one.
    const first = await until((s) => s.type === "chart.snapshot", 30_000);
    if (first && !(first.m?.candles as unknown[] | undefined)?.length) await until((s) => s.type === "chart.snapshot", 30_000);
    const log: Seen[] = [];
    const rec = (s: Seen) => log.push(s);
    listeners.push(rec);
    const t0 = performance.now();
    send({ type: "replay.control", action: "day", value: day });
    // The owner presses Play right after choosing the day.
    send({ type: "replay.control", action: "speed", value: speed });
    send({ type: "replay.control", action: "play" });
    const tPlay = performance.now();
    let startNow: number | null = null;
    // The rebuild's end: the snapshot the Resync sends for this symbol after the day switch.
    const snap = await until((s) => s.type === "chart.snapshot", timeoutS * 1000);
    const lastClockBefore = [...log].reverse().find((s) => s.type === "replay.clock");
    startNow = lastClockBefore ? clockOf(lastClockBefore)!.now : null;
    const motion = await until((s) => s.type === "replay.clock" && clockOf(s)!.playing && startNow !== null && clockOf(s)!.now > startNow, 30_000);
    const upd = await until((s) => s.type === "chart.update", 30_000);
    listeners = listeners.filter((l) => l !== rec);
    const firstClock = log.find((s) => s.type === "replay.clock");
    const bytesByType: Record<string, [number, number]> = {};
    for (const s of log) {
      const b = (bytesByType[s.type] ??= [0, 0]);
      b[0]++;
      b[1] += s.bytes;
    }
    const r = {
      day,
      symbol,
      firstAnswerMs: firstClock ? Math.round(firstClock.t - t0) : null,
      snapshotMs: snap ? Math.round(snap.t - t0) : null,
      snapshotKB: snap ? Math.round(snap.bytes / 1024) : null,
      startAt: startNow ? et(startNow) : null,
      firstMotionMs: motion ? Math.round(motion.t - tPlay) : null,
      firstUpdateMs: upd ? Math.round(upd.t - tPlay) : null,
      frames: Object.fromEntries(Object.entries(bytesByType).map(([k, [n, b]]) => [k, { n, kb: Math.round(b / 1024) }])),
    };
    console.log(JSON.stringify(r));
    results.push(r);
  }
}

if (restore) {
  const c = state0.clock as { nowNs?: number; now: number; playing: boolean };
  send({ type: "replay.control", action: "pause" });
  if (state0.day) {
    send({ type: "replay.control", action: "day", value: state0.day });
    await until((s) => s.type === "chart.snapshot", timeoutS * 1000);
  }
  send({ type: "replay.control", action: "seek", value: c.now });
  await until((s) => s.type === "chart.snapshot", timeoutS * 1000);
  send({ type: "replay.control", action: "pause" });
  await Bun.sleep(500);
}
if (args.get("out")) await Bun.write(args.get("out")!, JSON.stringify({ base: base.replace(/\/\/.*@/, "//"), at: new Date().toISOString(), results }, null, 2));
ws.close();
process.exit(0);
