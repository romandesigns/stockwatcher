// What a phone-like client is sent while a recorded open replays, by frame type.
//
//   bun tools/latency/ws-traffic.ts --url ws://127.0.0.1:8790/ws --symbols RGTI,SILO,SANA,QBTS \
//     [--timeframe 1m] [--secs 300] [--coalesce 150] [--tape on|off] [--compact] [--web]
//
// The server must be in replay mode, paused (REPLAY_AUTOPLAY=0), positioned just before the
// window. The script subscribes four charts as apps/mobile does (default indicators, levels,
// the 1500-bar limit), plays at 1x and counts frames, bytes and JSON.parse time on this machine
// (a desktop: a phone's JS engine is several times slower). The server's own per-connection
// figures are its `ws client traffic` log line (crates/server/src/wire_traffic.rs).

const args = new Map<string, string>();
for (let i = 2; i < process.argv.length; i++) {
  const a = process.argv[i]!;
  if (!a.startsWith("--")) continue;
  const v = process.argv[i + 1];
  args.set(a.slice(2), v && !v.startsWith("--") ? (i++, v) : "1");
}
const url = args.get("url") ?? "ws://127.0.0.1:8790/ws";
const symbols = (args.get("symbols") ?? "").split(",").filter(Boolean);
const secs = Number(args.get("secs") ?? 300);
const timeframe = args.get("timeframe") ?? "1m";
const coalesce = Number(args.get("coalesce") ?? 0);

const INDICATORS = [
  { id: "ema-9", kind: "ema", period: 9 },
  { id: "ema-20", kind: "ema", period: 20 },
  { id: "vwap", kind: "vwap" },
  { id: "macd", kind: "macd", fast: 12, slow: 26, signal: 9 },
];

type Count = { frames: number; bytes: number };
const kinds = new Map<string, Count>();
const perSecond: Count[] = [];
let parseMs = 0;
let started = 0;
let snapshotBytes = { chart: 0, indicators: 0 };

const ws = new WebSocket(url);
const send = (m: unknown) => ws.send(JSON.stringify(m));
let snapshots = 0;
ws.onopen = () => send({ type: "hello", client: "traffic", source: "replay" });
ws.onclose = (e) => {
  if (!done) {
    console.error("closed", e.code, e.reason);
    process.exit(1);
  }
};
let done = false;
let features: string[] = [];
ws.onmessage = (ev) => {
  const raw = ev.data as string;
  const t0 = performance.now();
  const m = JSON.parse(raw);
  const dt = performance.now() - t0;
  if (m.type === "welcome") {
    features = m.features;
    const phone = { ...(coalesce ? { coalesce } : {}), ...(args.get("tape") === "off" ? { tape: false } : {}), ...(args.has("compact") ? { compact: true } : {}) };
    symbols.forEach((symbol, i) =>
      send({ type: "chart.subscribe", id: `d${i}`, symbol, timeframe, profileBin: 0.01, indicators: INDICATORS, rth: false, levels: true, limit: args.has("web") ? undefined : 1500, ...phone }),
    );
    return;
  }
  if (m.type === "ping") return send({ type: "pong", ts: m.ts });
  if (m.type === "error") console.error(raw);
  if (!started) {
    if (m.type === "chart.snapshot") snapshotBytes.chart += raw.length;
    if (m.type === "chart.indicators") {
      snapshotBytes.indicators += raw.length;
      if (++snapshots === symbols.length) {
        setTimeout(() => {
          started = performance.now();
          send({ type: "replay.control", action: "speed", value: 1 });
          send({ type: "replay.control", action: "play" });
          setTimeout(finish, secs * 1000);
        }, 1500);
      }
    }
    return;
  }
  if (done) return;
  parseMs += dt;
  const c = kinds.get(m.type) ?? { frames: 0, bytes: 0 };
  c.frames++;
  c.bytes += raw.length;
  kinds.set(m.type, c);
  const s = Math.floor((performance.now() - started) / 1000);
  const p = (perSecond[s] ??= { frames: 0, bytes: 0 });
  p.frames++;
  p.bytes += raw.length;
};

function finish() {
  done = true;
  send({ type: "replay.control", action: "pause" });
  const total = [...kinds.values()].reduce((a, b) => ({ frames: a.frames + b.frames, bytes: a.bytes + b.bytes }), { frames: 0, bytes: 0 });
  const seconds = Array.from({ length: secs }, (_, i) => perSecond[i] ?? { frames: 0, bytes: 0 });
  const sorted = (k: keyof Count) => seconds.map((s) => s[k]).sort((a, b) => a - b);
  const pct = (k: keyof Count, q: number) => sorted(k)[Math.min(secs - 1, Math.floor(q * secs))]!;
  console.log(
    JSON.stringify(
      {
        symbols,
        timeframe,
        secs,
        coalesce,
        tape: args.get("tape") ?? "on",
        compact: args.has("compact"),
        framesPerSec: +(total.frames / secs).toFixed(1),
        kbPerSec: +(total.bytes / secs / 1000).toFixed(1),
        p50: { frames: pct("frames", 0.5), kb: +(pct("bytes", 0.5) / 1000).toFixed(1) },
        p95: { frames: pct("frames", 0.95), kb: +(pct("bytes", 0.95) / 1000).toFixed(1) },
        max: { frames: pct("frames", 1), kb: +(pct("bytes", 1) / 1000).toFixed(1) },
        parseMsPerSec: +(parseMs / secs).toFixed(2),
        openKb: { chart: +(snapshotBytes.chart / 1000).toFixed(1), indicators: +(snapshotBytes.indicators / 1000).toFixed(1) },
        kinds: Object.fromEntries([...kinds].sort((a, b) => b[1].bytes - a[1].bytes).map(([k, c]) => [k, { framesPerSec: +(c.frames / secs).toFixed(1), kbPerSec: +(c.bytes / secs / 1000).toFixed(1), avgBytes: Math.round(c.bytes / c.frames) }])),
        coalesceOffered: features.includes("chart.coalesce.v1"),
      },
      null,
      1,
    ),
  );
  ws.close();
  setTimeout(() => process.exit(0), 300);
}
