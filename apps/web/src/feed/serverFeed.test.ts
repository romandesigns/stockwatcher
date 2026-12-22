import { afterEach, expect, test } from "bun:test";
import type { PressureMessage } from "@stockwatcher/shared";
import { createServerFeed } from "./serverFeed.ts";

class Socket {
  static instances: Socket[] = [];
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  sent: object[] = [];
  listeners: ((ev: { data: unknown }) => void)[] = [];
  constructor() { Socket.instances.push(this); }
  addEventListener(_type: string, fn: (ev: { data: unknown }) => void) { this.listeners.push(fn); }
  send(data: string) { this.sent.push(JSON.parse(data)); }
  close() { this.readyState = 3; this.onclose?.({}); }
  open() { this.readyState = 1; this.onopen?.({}); }
  receive(value: object) { for (const fn of this.listeners) fn({ data: JSON.stringify(value) }); }
}

const realSocket = globalThis.WebSocket;
let cleanup: (() => void) | undefined;
afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  globalThis.WebSocket = realSocket;
  Socket.instances = [];
});

test("web pressure stays last-known through reconnect until the replacement frame arrives", async () => {
  globalThis.WebSocket = Socket as unknown as typeof WebSocket;
  const feed = createServerFeed({ url: "ws://local-fixture.invalid/ws", source: "live" });
  cleanup = () => feed.close();
  const pressure = feed.pressure!;
  const off = pressure.subscribe(() => {});
  const socket = Socket.instances[0]!;
  const welcome = { type: "welcome", version: "test", commit: "test", heartbeatSecs: 15 };
  socket.open(); socket.receive(welcome);
  expect(pressure.status()).toEqual({ connected: false, asOf: null });
  const frame: PressureMessage = { type: "pressure.snapshot", t: 1234, board: [{ s: "TEST", p: 2, o: 2, risk: 75, side: "bull", rise: 40, riseSecs: 30, band: 2.1, toBand: 5, pressure: 80, buyShare: 0.8, pace: 4 }] };
  socket.receive(frame);
  const board = pressure.get();
  expect(pressure.status()).toEqual({ connected: true, asOf: 1234 });
  socket.close();
  expect(pressure.get()).toBe(board);
  expect(pressure.status()).toEqual({ connected: false, asOf: 1234 });
  await new Promise((resolve) => setTimeout(resolve, 550));
  const reopened = Socket.instances[1]!;
  expect(reopened).toBeDefined();
  reopened.open(); reopened.receive(welcome);
  expect(reopened.sent).toContainEqual({ type: "pressure.subscribe" });
  expect(pressure.status().connected).toBe(false);
  socket.receive({ ...frame, t: 9999 });
  expect(pressure.status()).toEqual({ connected: false, asOf: 1234 });
  reopened.receive({ ...frame, t: 2234, board: [] });
  expect(pressure.status()).toEqual({ connected: true, asOf: 2234 });
  expect(pressure.get()).toEqual([]);
  off();
  expect(pressure.status()).toEqual({ connected: false, asOf: null });
});

test("a practice notice reaches the practice toasts only, never the live notifier; a live notice reaches both", () => {
  globalThis.WebSocket = Socket as unknown as typeof WebSocket;
  const handled: unknown[] = [];
  const notifier = { notifyMessage: () => null, handle: (m: unknown) => (handled.push(m), true), attach: () => () => {} };
  const feed = createServerFeed({ url: "ws://local-fixture.invalid/ws", source: "replay", notifier });
  cleanup = () => feed.close();
  const practice: unknown[] = [];
  const live: unknown[] = [];
  feed.practiceNotices!.subscribe((m) => practice.push(m));
  feed.liveNotices!.subscribe((m) => live.push(m));
  const socket = Socket.instances[0]!;
  socket.open();
  socket.receive({ type: "welcome", version: "test", commit: "test", heartbeatSecs: 15, features: ["runners.notice.v1", "practice.notice.v1"] });
  const notice = { alertId: "2026-11-17-CJMB-1", symbol: "CJMB", kind: "runners.new", title: "CJMB · Runners", body: "$120k in 5 min", at: 1 };
  socket.receive({ type: "practice.notice", practice: true, id: "practice-runners-new-2026-11-17-CJMB-1", day: "2026-11-17", ...notice });
  expect(practice).toHaveLength(1);
  expect(handled).toEqual([]);
  expect(live).toEqual([]);
  socket.receive({ type: "runners.notice", id: "runners-new-2026-11-17-CJMB-1", ...notice });
  expect(handled).toHaveLength(1);
  expect(live).toHaveLength(1);
  expect(practice).toHaveLength(1);
});

test("a replay command made while reconnecting goes out after the reconnect's welcome, once (the Practice-page freeze)", async () => {
  globalThis.WebSocket = Socket as unknown as typeof WebSocket;
  const feed = createServerFeed({ url: "ws://local-fixture.invalid/ws", source: "replay" });
  cleanup = () => feed.close();
  const welcome = { type: "welcome", version: "test", commit: "test", heartbeatSecs: 15 };
  const socket = Socket.instances[0]!;
  socket.open();
  socket.receive(welcome);
  expect(feed.control({ action: "pause" })).toBe("sent");
  expect(socket.sent).toContainEqual({ type: "replay.control", action: "pause" });
  socket.close();
  // Dropped silently before: the press did nothing and said nothing.
  expect(feed.control({ action: "speed", value: 5 })).toBe("held");
  expect(feed.control({ action: "pause" })).toBe("held");
  expect(feed.control({ action: "play" })).toBe("held");
  await new Promise((resolve) => setTimeout(resolve, 550));
  const reopened = Socket.instances[1]!;
  reopened.open();
  // Not before the server accepted the connection.
  expect(reopened.sent.filter((m) => (m as { type: string }).type === "replay.control")).toEqual([]);
  reopened.receive(welcome);
  // The newest of each kind, in order: the pause the play replaced is not sent.
  expect(reopened.sent.filter((m) => (m as { type: string }).type === "replay.control")).toEqual([
    { type: "replay.control", action: "speed", value: 5 },
    { type: "replay.control", action: "play" },
  ]);
  // A later reconnect does not send them again.
  reopened.close();
  await new Promise((resolve) => setTimeout(resolve, 1100));
  const third = Socket.instances[2]!;
  third.open();
  third.receive(welcome);
  expect(third.sent.filter((m) => (m as { type: string }).type === "replay.control")).toEqual([]);
});

test("a socket given up on cannot overwrite the replacement's paper account", async () => {
  // Abandoned sockets stay CLOSING (no close event yet) and may still deliver frames.
  class Closing extends Socket { override close() { this.readyState = 2; } }
  globalThis.WebSocket = Closing as unknown as typeof WebSocket;
  const feed = createServerFeed({ url: "ws://local-fixture.invalid/ws", source: "live", probeTimeoutMs: 20 });
  cleanup = () => feed.close();
  const paper = feed.paper!;
  const seen: number[] = [];
  paper.subscribe((m) => { if (m.type === "paper.state") seen.push(m.seq); });
  const state = (seq: number) => ({ type: "paper.state", simulated: true, broker: "simulator", seq, account: { cash: 1, equity: 1, buyingPower: 1, realized: 0 }, orders: [], positions: [], fills: [] });
  const old = Socket.instances[0]!;
  old.open();
  old.receive({ type: "welcome", version: "t", commit: "t", heartbeatSecs: 15 });
  old.receive(state(10));
  feed.checkConnection!(); // no answer: the client abandons `old` and connects again
  await new Promise((resolve) => setTimeout(resolve, 60));
  const next = Socket.instances.at(-1)!;
  expect(next).not.toBe(old);
  next.open();
  next.receive({ type: "welcome", version: "t", commit: "t", heartbeatSecs: 15 });
  next.receive(state(12));
  old.receive(state(9)); // a frame the old connection had buffered
  expect(paper.latest()?.seq).toBe(12);
  expect(seen).toEqual([10, 12]);
});
