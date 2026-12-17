import { describe, expect, test } from "bun:test";
import { bandEtaShort, bandEtaText, bandLine, bandLineShort, bandEtaSentence, buildupCue, buildupWithEta, buildupCueShort, buildupSentence, createPressureChannel, gaugeCaption, gaugeGeometry, gaugeTone, haltLine, haltPause, haltSentence, LULD_PAUSE_MS, NO_BUILDUPS, pressureBoardFrom, pressureFreshnessLine, riskPhrase } from "./pressure.ts";
import { parseServerMessage, type PressureMessage } from "./protocol.ts";
import { createWsClient, type WebSocketLike } from "./ws.ts";

const T = 1_792_075_200_000;
const update: PressureMessage = {
  type: "pressure.update",
  t: T,
  board: [
    { s: "SAFX", p: 0.2881, pc: 0.1403, o: 0.15, risk: 83, side: "bull", rise: 52, riseSecs: 30, band: 0.31, toBand: 7.6, toBandSecs: 112, pressure: 91, buyShare: 0.84, pace: 9.2 },
    { s: "ZTG", p: 0.7639, o: 0.623, risk: 100, side: "bull", rise: 40, riseSecs: 30, band: 0.7639, toBand: 0, pressure: 88, buyShare: 0.81, pace: 7.7, halt: { start: 1_792_075_200_000, reason: "LUDP" } },
    { s: "OPENW", p: 0.1196, pc: 0.1364, o: 0.13, risk: 61, side: "bear", rise: 33, riseSecs: 30, band: 0.1101, toBand: 7.94, pressure: 74, buyShare: 0.21, pace: 4.9 },
  ],
};

describe("pressure board", () => {
  test("cards keep the server's order and take the quote board's change rule", () => {
    const b = pressureBoardFrom(update);
    expect(b.map((c) => c.symbol)).toEqual(["SAFX", "ZTG", "OPENW"]);
    expect(b[0]!.changePct).toBeCloseTo(105.35, 2); // against the previous close
    expect(b[1]!.changePct).toBeCloseTo(22.62, 2); // no previous close: the open
    expect(b[1]!.halt?.reason).toBe("LUDP");
    expect(b[2]!.side).toBe("bear");
    expect("halt" in b[0]!).toBe(false);
    // The gauge reads the risk; the pressure and its inputs ride along for the tooltip.
    expect([b[0]!.risk, b[0]!.pressure, b[0]!.rise, b[0]!.riseSecs, b[0]!.band, b[0]!.toBand]).toEqual([83, 91, 52, 30, 0.31, 7.6]);
  });

  test("the countdown rides on the card, never on a halted one", () => {
    const b = pressureBoardFrom(update);
    expect(b[0]!.toBandSecs).toBe(112);
    expect("toBandSecs" in b[2]!).toBe(false); // an older server, or not moving toward the band
    const halted = pressureBoardFrom({ ...update, board: [{ ...update.board[1]!, toBandSecs: 0 }] });
    expect("toBandSecs" in halted[0]!).toBe(false);
  });

  test("the countdown words match the server's (crates/server/src/pressure.rs the_countdown_words)", () => {
    const cases: [number, string][] = [
      [0, "at the band"],
      [1, "<30 s"],
      [29, "<30 s"],
      [30, "~30 s"],
      [44, "~45 s"],
      [47, "~45 s"],
      [48, "~50 s"],
      [89, "~90 s"],
      [90, "~2 min"],
      [149, "~2 min"],
      [150, "~3 min"],
      [600, "~10 min"],
    ];
    for (const [secs, text] of cases) expect(bandEtaText(secs)).toBe(text);
  });

  test("the band line: the band price and the time to it at this pace", () => {
    const fmt = (p: number) => `$${p.toFixed(2)}`;
    const up = { side: "bull" as const, band: 3.63, toBandSecs: 112 };
    expect(bandLine(up, fmt)).toBe("Upper band $3.63 · ~2 min at this pace");
    expect(bandLineShort(up, fmt)).toBe("↑ $3.63 · ~2 min");
    expect(bandEtaShort(up)).toBe("~2 min");
    expect(bandEtaSentence(up)).toBe("about 2 min to the band at this pace");
    expect(bandEtaSentence({ ...up, toBandSecs: 12 })).toBe("under 30 s to the band at this pace");
    expect(bandEtaSentence({ ...up, toBandSecs: 0 })).toBe("");
    expect(buildupWithEta({ ...up, rise: 45, riseSecs: 30, toBand: 1.2 }, fmt)).toBe("buying pressure up 45 points in 30 seconds, 1.2% from the upper LULD band at $3.63, about 2 min to the band at this pace");
    expect(bandLine({ ...up, toBandSecs: 0 }, fmt)).toBe("Upper band $3.63 · at the band");
    expect(bandLineShort({ ...up, toBandSecs: 0 }, fmt)).toBe("↑ $3.63 · at band");
    // Not moving toward it: the band only, no time.
    const down = { side: "bear" as const, band: 0.1101 };
    expect(bandLine(down, (p) => `$${p}`)).toBe("Lower band $0.1101");
    expect(bandEtaShort(down)).toBe("");
    // Halted: no countdown even if one were set.
    expect(bandLine({ ...up, halt: { start: T, reason: "LUDP" } }, fmt)).toBe("Upper band $3.63");
  });

  test("parseServerMessage knows the pressure frames", () => {
    expect(parseServerMessage(JSON.stringify(update))?.type).toBe("pressure.update");
    expect(parseServerMessage(JSON.stringify({ ...update, type: "pressure.snapshot" }))?.type).toBe("pressure.snapshot");
  });

  test("the channel opts in with the first listener and out (emptied) with the last", () => {
    const calls: string[] = [];
    const ch = createPressureChannel({ subscribe: () => calls.push("sub"), unsubscribe: () => calls.push("unsub") });
    let seen = 0;
    const a = ch.subscribe(() => seen++);
    const b = ch.subscribe(() => seen++);
    ch.apply(update);
    expect(seen).toBe(2);
    expect(ch.get().length).toBe(3);
    a();
    expect(calls).toEqual(["sub"]);
    b();
    expect(calls).toEqual(["sub", "unsub"]);
    expect(ch.get().length).toBe(0);
  });

  test("status snapshots are stable; reopening is stale until a replacement frame", () => {
    const ch = createPressureChannel({ subscribe() {}, unsubscribe() {} });
    let seen = 0;
    const off = ch.subscribe(() => seen++);
    const empty = ch.status();
    expect(empty).toEqual({ connected: false, asOf: null });
    expect(ch.status()).toBe(empty);
    ch.setConnected(true);
    expect(ch.status()).toBe(empty);
    expect(seen).toBe(0);
    ch.apply(update);
    expect(ch.status()).toEqual({ connected: true, asOf: update.t });
    const live = ch.status();
    const board = ch.get();
    expect(ch.status()).toBe(live);
    expect(seen).toBe(1);
    ch.apply(update);
    expect(ch.status()).toBe(live); // unchanged status never allocates a new snapshot
    expect(seen).toBe(2);
    ch.setConnected(false);
    const stale = ch.status();
    expect(stale).toEqual({ connected: false, asOf: update.t });
    expect(ch.get()).toEqual(board); // retained only as last known, never as live
    expect(seen).toBe(3); // status alone must wake the UI
    ch.setConnected(false);
    ch.setConnected(true);
    expect(ch.status()).toBe(stale);
    expect(seen).toBe(3);
    ch.apply({ ...update, type: "pressure.snapshot", t: T + 1000, board: [] });
    expect(ch.status()).toEqual({ connected: true, asOf: T + 1000 });
    expect(ch.get()).toEqual([]); // absent retained rows are discarded by the new snapshot
    off();
    expect(ch.status()).toBe(empty);
    expect(ch.get()).toEqual([]);
  });

  test("last-known labels use the frame time and disappear only after a frame", () => {
    const hhmm = (ms: number) => new Date(ms).toISOString().slice(11, 16);
    expect(pressureFreshnessLine({ connected: false, asOf: null }, hhmm)).toBe("Reconnecting");
    expect(pressureFreshnessLine({ connected: false, asOf: T }, hhmm)).toBe(`Reconnecting · last ${hhmm(T)}`);
    expect(pressureFreshnessLine({ connected: true, asOf: update.t }, hhmm)).toBe("");
  });

  test("as-of is only a label; an unchanged board stays connected without an age timeout", () => {
    const ch = createPressureChannel({ subscribe() {}, unsubscribe() {} });
    const off = ch.subscribe(() => {});
    ch.apply({ ...update, t: 1 }); // deliberately old frame time
    expect(ch.status()).toEqual({ connected: true, asOf: 1 });
    ch.setConnected(true);
    expect(ch.status().connected).toBe(true);
    off();
  });
});

describe("halt lines", () => {
  const hhmm = (ms: number) => new Date(ms).toISOString().slice(11, 16);
  const start = Date.UTC(2026, 9, 16, 14, 42);
  test("a LULD pause shows its expected reopening, approximate", () => {
    expect(haltLine({ start, reason: "LUDP" }, hhmm)).toBe("Halted ~14:47");
    expect(start + LULD_PAUSE_MS).toBe(Date.UTC(2026, 9, 16, 14, 47));
    expect(haltSentence({ start, reason: "LUDP" }, hhmm)).toBe("halted at 14:42 by a LULD pause, reopening about 14:47");
  });
  test("a server that decides the reopening is taken at its word", () => {
    const est = { start, reason: "LUDP", reopenEst: start + 300_000, extended: false };
    expect(haltPause(est)).toEqual({ luld: true, reopenAt: start + 300_000, extended: false });
    // Extended: never the old five minutes again, and no invented time.
    const ext = { start, reason: "LUDP", extended: true };
    expect(haltPause(ext)).toEqual({ luld: true, reopenAt: null, extended: true });
    expect(haltLine(ext, hhmm)).toBe("Halted 14:42 · extended");
    expect(haltSentence(ext, hhmm)).toBe("halted at 14:42 by a LULD pause, extended, no reopening time yet");
    // The closing auction reopens it: a pause with no time.
    const close = { start, reason: "LUDP", extended: false };
    expect(haltLine(close, hhmm)).toBe("Halted 14:42");
    expect(haltSentence(close, hhmm)).toBe("halted at 14:42 by a LULD pause");
    // The CTA's own reason for the same pause.
    expect(haltSentence({ ...est, reason: "M" }, hhmm)).toBe("halted at 14:42 by a LULD pause, reopening about 14:47");
  });
  test("the pause clock: once a second, only while a pause counts down, from the server alone", () => {
    const ch = createPressureChannel({ subscribe() {}, unsubscribe() {} });
    let seen = 0;
    const off = ch.subscribe(() => seen++);
    const board = (halt?: object) => [{ ...update.board[0]!, ...(halt ? { halt: { start, reason: "LUDP", ...halt } } : {}) }];
    const frame = (halt?: object) => ch.apply({ ...update, t: start, board: board(halt) } as typeof update);
    frame({ reopenEst: start + 300_000, extended: false });
    ch.applyClock(start + 1_000);
    expect(ch.status().now).toBeUndefined(); // an older server: no clock
    ch.setServerClock(true);
    seen = 0;
    for (const ms of [1_000, 1_250, 1_900, 2_000]) ch.applyClock(start + ms);
    expect([seen, ch.status().now]).toEqual([2, start + 2_000]);
    ch.applyClock(start - 5_000); // a seek back
    expect([seen, ch.status().now]).toEqual([3, start - 5_000]);
    frame({ extended: true });
    seen = 0;
    ch.applyClock(start + 400_000);
    frame();
    seen = 0;
    ch.applyClock(start + 500_000);
    expect(seen).toBe(0);
    ch.setServerClock(false);
    expect(ch.status().now).toBeUndefined();
    off();
  });
  test("any other halt shows when it started (it has no expected end)", () => {
    expect(haltLine({ start, reason: "T1" }, hhmm)).toBe("Halted 14:42");
    expect(haltSentence({ start, reason: "T1" }, hhmm)).toBe("halted at 14:42 (T1)");
  });
});

describe("gauge", () => {
  test("zero draws no fill; the track is the top half ring", () => {
    const g = gaugeGeometry(0);
    expect(g.value).toBeNull();
    expect(g.label).toBe(0);
    expect(g.track).toBe("M 26.00 100.00 A 74 74 0 0 1 174.00 100.00");
  });
  test("half ends at the top, full is the whole track, out of range clamps", () => {
    expect(gaugeGeometry(50).value).toMatch(/ 100\.00 26\.00$/);
    const full = gaugeGeometry(140);
    expect(full.label).toBe(100);
    expect(full.value).toBe(full.track);
    expect(gaugeGeometry(Number.NaN).label).toBe(0);
  });
  test("the build-up's side takes the colour; halted is neutral", () => {
    expect(gaugeTone("bull", false)).toBe("good");
    expect(gaugeTone("bear", false)).toBe("critical");
    expect(gaugeTone("bear", true)).toBe("halted");
    expect(gaugeCaption("bear", false)).toBe("limit-down risk");
    expect(gaugeCaption("bull", false)).toBe("limit-up risk");
    expect(riskPhrase({ side: "bear", risk: 74.4 })).toBe("limit-down halt risk 74 of 100");
  });
});

describe("build-up cue", () => {
  const up = { side: "bull" as const, rise: 45, riseSecs: 30, toBand: 1.23, band: 5.5 };
  test("the line under the ticker: the rise over the horizon and the distance to the band", () => {
    expect(buildupCue(up)).toBe("+45 in 30s · 1.2% to LULD up");
    expect(buildupCue({ ...up, side: "bear", toBand: 0.4 })).toBe("+45 in 30s · 0.4% to LULD down");
    expect(buildupCue({ ...up, toBand: 0 })).toBe("+45 in 30s · at LULD up");
    // A member whose build-up stopped (inside the exit hold, or after a halt) can read negative.
    expect(buildupCue({ ...up, rise: -3 })).toBe("−3 in 30s · 1.2% to LULD up");
  });
  test("the phone's mini cell", () => {
    expect(buildupCueShort(up)).toBe("+45 · 1.2%↑");
    expect(buildupCueShort({ ...up, side: "bear", toBand: 0 })).toBe("+45 · at↓");
  });
  test("spelled out", () => {
    expect(buildupSentence(up, (p) => `$${p.toFixed(2)}`)).toBe("buying pressure up 45 points in 30 seconds, 1.2% from the upper LULD band at $5.50");
    expect(buildupSentence({ ...up, side: "bear", toBand: 0, band: 4.5 }, (p) => `$${p.toFixed(2)}`)).toBe("selling pressure up 45 points in 30 seconds, at the lower LULD band at $4.50");
  });
  test("an empty board says so", () => {
    expect(NO_BUILDUPS).toBe("No build-ups right now");
  });
});

class FakeSocket implements WebSocketLike {
  static last: FakeSocket | null = null;
  readyState = 0;
  sent: string[] = [];
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  constructor() {
    FakeSocket.last = this;
  }
  send(data: string) {
    this.sent.push(data);
  }
  close() {
    this.readyState = 3;
    this.onclose?.({});
  }
}

test("the ws client forwards pressure frames only while subscribed, and resubscribes after a reconnect", async () => {
  const got: string[] = [];
  const client = createWsClient({ url: "ws://x/ws", createSocket: () => new FakeSocket(), onPressure: (m) => got.push(m.type), baseDelayMs: 1, maxDelayMs: 1, random: () => 0 });
  const open = (s: FakeSocket) => {
    s.readyState = 1;
    s.onopen?.({});
    s.onmessage?.({ data: JSON.stringify({ type: "welcome", version: "0", commit: "x", heartbeatSecs: 15 }) });
  };
  const first = FakeSocket.last!;
  open(first);
  first.onmessage?.({ data: JSON.stringify(update) });
  expect(got).toEqual([]);
  client.subscribePressure();
  expect(first.sent.at(-1)).toBe(JSON.stringify({ type: "pressure.subscribe" }));
  first.onmessage?.({ data: JSON.stringify(update) });
  expect(got).toEqual(["pressure.update"]);
  first.close();
  await new Promise((r) => setTimeout(r, 10));
  const second = FakeSocket.last!;
  expect(second).not.toBe(first);
  open(second);
  expect(second.sent).toContain(JSON.stringify({ type: "pressure.subscribe" }));
  client.unsubscribePressure();
  second.onmessage?.({ data: JSON.stringify(update) });
  expect(got).toEqual(["pressure.update"]);
  client.close();
});
