import { describe, expect, test } from "bun:test";
import { applyMoversMessage, createMoversChannel, EMPTY_MOVERS, gainersRange, gainersView, liveSession, moversCount, parseGainersPick, pickSession, type MoversState } from "./movers.ts";
import type { MoverRowWire, MoversSessions } from "./protocol.ts";
import { parseServerMessage } from "./protocol.ts";
import { createWsClient, type WebSocketLike } from "./ws.ts";

// Top Gainers by trading session (crates/server/src/movers.rs): the day frames carry `sessions`,
// and `movers.session.*` frames carry the followed session's list.

const row = (symbol: string, o: Partial<MoverRowWire> = {}): MoverRowWire => ({ symbol, price: 3_000_000, ref: 2_000_000, chg: 50, dv: 450_000, volume: 150_000, trades: 150, ...o });

const SESSIONS: MoversSessions = {
  date: "2026-11-27",
  live: "after",
  list: [
    { session: "overnight", range: "20:00–04:00", state: "closed" },
    { session: "pre", range: "04:00–09:30", state: "closed" },
    { session: "regular", range: "09:30–13:00", state: "closed" },
    { session: "after", range: "13:00–17:00", state: "live" },
  ],
};

const day = applyMoversMessage(EMPTY_MOVERS, { type: "movers.snapshot", t: 1, gainers: ["DAY"], bull: [], bear: [], rows: [row("DAY")], sessions: SESSIONS }).state;

const picked = (pick: MoversState["pick"]): MoversState => ({ ...day, pick });

describe("the day frames' sessions", () => {
  test("a snapshot sets them, an update keeps them unless it carries new ones", () => {
    expect(liveSession(day)).toBe("after");
    const kept = applyMoversMessage(day, { type: "movers.update", t: 2, rows: [] }).state;
    expect(kept.sessions).toBe(day.sessions);
    const moved = applyMoversMessage(day, { type: "movers.update", t: 3, rows: [], sessions: { ...SESSIONS, live: null } }).state;
    expect(liveSession(moved)).toBeNull();
    // An older server sends none.
    expect(applyMoversMessage(EMPTY_MOVERS, { type: "movers.snapshot", t: 1, gainers: [], bull: [], bear: [], rows: [] }).state.sessions).toBeNull();
  });

  test("ranges come from the server (an early close), else a normal day's; Day is against the close", () => {
    expect(gainersRange(day, "regular")).toBe("09:30–13:00");
    expect(gainersRange(EMPTY_MOVERS, "after")).toBe("16:00–20:00");
    expect(gainersRange(day, "day")).toBe("vs close");
  });
});

describe("session frames", () => {
  test("only the followed session's frames are kept; an update merges like the day's", () => {
    const ignored = applyMoversMessage(day, { type: "movers.session.snapshot", t: 2, session: "pre", date: "2026-11-27", state: "closed", range: "04:00–09:30", gainers: ["AAA"], rows: [row("AAA")] });
    expect(ignored.state.session).toBeNull();

    const pre = picked("pre");
    const snap = applyMoversMessage(pre, {
      type: "movers.session.snapshot",
      t: 2,
      session: "pre",
      date: "2026-11-27",
      state: "closed",
      range: "04:00–09:30",
      gainers: ["AAA", "BBB"],
      rows: [row("AAA", { day_line_start: 5, day_line_from: 0, day_line: [1, 2] }), row("BBB", { chg: 10 })],
    }).state;
    expect(snap.session!.gainers).toEqual(["AAA", "BBB"]);
    expect(snap.gainers).toEqual(["DAY"]);
    const up = applyMoversMessage(snap, { type: "movers.session.update", t: 3, session: "pre", date: "2026-11-27", state: "closed", range: "04:00–09:30", rows: [row("AAA", { day_line_start: 5, day_line_from: 2, day_line: [3] })], gone: ["BBB"], gainers: ["AAA"] });
    expect(up.resync).toBe(false);
    expect(up.state.session!.rows.get("AAA")!.day_line).toEqual([1, 2, 3]);
    expect(up.state.session!.rows.has("BBB")).toBe(false);
    // A day snapshot (a resync) keeps the session's rows.
    expect(applyMoversMessage(up.state, { type: "movers.snapshot", t: 4, gainers: [], bull: [], bear: [], rows: [] }).state.session).toBe(up.state.session);
    // A slice it cannot place asks for a snapshot.
    const bad = applyMoversMessage(snap, { type: "movers.session.update", t: 3, session: "pre", date: null, state: null, range: null, rows: [row("AAA", { day_line_start: 5, day_line_from: 9, day_line: [3] })] });
    expect(bad.resync).toBe(true);
    // An update before its snapshot (a switch in flight) waits for the snapshot.
    const early = applyMoversMessage(picked("regular"), { type: "movers.session.update", t: 3, session: "regular", date: null, state: null, range: null, rows: [row("AAA")] });
    expect(early.state.session).toBeNull();
  });

  test("the parser accepts both session frame types", () => {
    expect(parseServerMessage(JSON.stringify({ type: "movers.session.snapshot", t: 1, session: "pre", gainers: [], rows: [] }))?.type).toBe("movers.session.snapshot");
    expect(parseServerMessage(JSON.stringify({ type: "movers.session.update", t: 1, session: "pre", rows: [] }))?.type).toBe("movers.session.update");
  });
});

describe("gainersView", () => {
  const sessionState = (state: "upcoming" | "live" | "closed", gainers: string[] = []): MoversState => ({
    ...picked("after"),
    session: { kind: "after", date: "2026-11-27", state, range: "13:00–17:00", gainers, rows: new Map(gainers.map((g) => [g, row(g)])), t: 1 },
  });

  test("Day is the panel as before", () => {
    const v = gainersView(day, "day");
    expect(v.rows.map((r) => r.symbol)).toEqual(["DAY"]);
    expect(v.caption).toBe("% today · $250K+");
    expect(v.changeWord).toBe("today");
    expect(v.note).toBeNull();
  });

  test("a session: its own rows, caption with its range, and a note only when empty", () => {
    const v = gainersView(sessionState("live", ["AAA"]), "after");
    expect(v.rows.map((r) => r.symbol)).toEqual(["AAA"]);
    expect(v.caption).toBe("% in after · 13:00–17:00 ET · $250K+");
    expect(v.shortCaption).toBe("After · 13:00–17:00 ET · % in session");
    expect(v.changeWord).toBe("in after-hours");
    expect(v.note).toBeNull();
    expect(gainersView(sessionState("upcoming"), "after").note).toBe("After-hours opens at 13:00 ET. The list fills from the first trade.");
    expect(gainersView(sessionState("live"), "after").note).toContain("No after-hours gainers yet");
    expect(gainersView(sessionState("closed"), "after").note).toBe("No after-hours gainers on Fri Nov 27.");
    // Loading (the snapshot is on its way): no rows, no note.
    expect(gainersView(picked("after"), "after")).toMatchObject({ rows: [], note: null });
  });

  test("a picked session keeps the panel up even while empty", () => {
    expect(moversCount(sessionState("upcoming"), "gainers")).toBe(1);
    expect(moversCount(sessionState("live", ["A", "B"]), "gainers")).toBe(2);
    expect(moversCount({ ...day, gainers: [] }, "gainers")).toBe(0);
  });

  test("a stored pick: known values, else Day", () => {
    expect(parseGainersPick("overnight")).toBe("overnight");
    expect(parseGainersPick("lunch")).toBe("day");
    expect(parseGainersPick(null)).toBe("day");
    expect(pickSession("day")).toBeNull();
    expect(pickSession("pre")).toBe("pre");
  });
});

describe("the channel's session choice", () => {
  test("setSession tells the socket, clears the old session's rows, and survives the last listener", () => {
    const calls: string[] = [];
    const ch = createMoversChannel({ subscribe: () => calls.push("sub"), unsubscribe: () => calls.push("unsub"), session: (k) => calls.push(`session:${k}`) });
    const off = ch.subscribe(() => {});
    ch.setSession!("pre");
    ch.apply({ type: "movers.session.snapshot", t: 1, session: "pre", date: "2026-11-27", state: "closed", range: "04:00–09:30", gainers: ["AAA"], rows: [row("AAA")] });
    expect(ch.get().session!.gainers).toEqual(["AAA"]);
    ch.setSession!("pre");
    ch.setSession!("regular");
    expect(ch.get().pick).toBe("regular");
    expect(ch.get().session).toBeNull();
    off();
    expect(ch.get().pick).toBe("regular");
    expect(calls).toEqual(["sub", "session:pre", "session:regular", "unsub"]);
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

test("the ws client sends the session after movers.subscribe, again after a reconnect, and forwards session frames", async () => {
  const got: string[] = [];
  const client = createWsClient({ url: "ws://x/ws", createSocket: () => new FakeSocket(), onMovers: (m) => got.push(m.type), baseDelayMs: 1, maxDelayMs: 1, random: () => 0 });
  const open = (s: FakeSocket) => {
    s.readyState = 1;
    s.onopen?.({});
    s.onmessage?.({ data: JSON.stringify({ type: "welcome", version: "0", commit: "x", heartbeatSecs: 15, features: ["movers.session.v1"] }) });
  };
  const frame = JSON.stringify({ type: "movers.session.update", t: 1, session: "pre", date: null, state: null, range: null, rows: [] });
  const first = FakeSocket.last!;
  open(first);
  // Picked before subscribing: nothing is sent until movers.subscribe.
  client.selectMoversSession("pre");
  expect(first.sent.some((m) => m.includes("movers.session"))).toBe(false);
  first.onmessage?.({ data: frame });
  expect(got).toEqual([]);
  client.subscribeMovers();
  expect(first.sent.slice(-2)).toEqual([JSON.stringify({ type: "movers.subscribe" }), JSON.stringify({ type: "movers.session", session: "pre" })]);
  first.onmessage?.({ data: frame });
  expect(got).toEqual(["movers.session.update"]);
  client.selectMoversSession(null);
  expect(first.sent.at(-1)).toBe(JSON.stringify({ type: "movers.session", session: null }));
  client.selectMoversSession("after");
  first.close();
  await new Promise((r) => setTimeout(r, 10));
  const second = FakeSocket.last!;
  open(second);
  expect(second.sent.slice(-2)).toEqual([JSON.stringify({ type: "movers.subscribe" }), JSON.stringify({ type: "movers.session", session: "after" })]);
  client.close();
});

test("the ws client never sends movers.session to a server without movers.session.v1", async () => {
  const client = createWsClient({ url: "ws://x/ws", createSocket: () => new FakeSocket(), baseDelayMs: 1, maxDelayMs: 1, random: () => 0 });
  const s = FakeSocket.last!;
  s.readyState = 1;
  s.onopen?.({});
  // An older server: no features (it would answer the unknown frame with an error).
  s.onmessage?.({ data: JSON.stringify({ type: "welcome", version: "0", commit: "x", heartbeatSecs: 15 }) });
  client.selectMoversSession("pre");
  client.subscribeMovers();
  client.selectMoversSession("after");
  expect(s.sent.some((m) => m.includes("movers.session"))).toBe(false);
  expect(s.sent).toContain(JSON.stringify({ type: "movers.subscribe" }));
  client.close();
});
