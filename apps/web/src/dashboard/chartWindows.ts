// Dashboard charts in their own windows (owner, 2026-12-21: "make the chart panels detachable so I
// drag them into a separate monitor if I need to").
//
// A detached chart keeps its slot of the synced panel document (app-state `dashboard`): the window
// it moved to renders the same slot, so a ticker or timeframe changed there is the same write a
// change on the dashboard would be, and reaches the dashboard (and every other device) through
// settings sync. What is THIS device's own is only WHICH slots are out in a window: a phone must
// never show a placeholder for a window open on the desktop. That list is kept in localStorage
// beside the cells' own screen layout (`sw-dash:<n>`, ChartCell's persistKey), so it survives a
// reload of the dashboard while the windows stay open.
//
// The windows talk over a BroadcastChannel (same origin: browser tabs and windows, and the desktop
// shell's webviews, which share one WebView2 profile):
//   dashboard → windows  `ping`   who is still open?
//                        `close`  Bring back was pressed: close yourself
//   window → dashboard   `here`   I show slot n (on open, `fresh`, and as the answer to every ping)
//                        `bye`    I am closing; my ticker and timeframe now, to put back in the cell
// `bye` comes from `pagehide`, which a browser fires when a window closes; a desktop window's
// close is reported by the shell too (`__stockwatcherChartWindowClosed`, chart_window.rs). Neither
// is guaranteed (a crash, a killed process), so the dashboard also pings while any chart is out and
// takes back a slot whose window stopped answering: a chart can never stay stranded as a
// placeholder. Pings, not window heartbeats: a minimized window's timers are throttled to once a
// minute, but its message events are still delivered at once.

import type { PanelKind } from "@stockwatcher/app-state";

/** How many charts a panel can show (app-state MAX_DASHBOARD_CHARTS). */
export const MAX_SLOTS = 4;
/** How often the dashboard asks which windows are still open, while any chart is out. */
export const PING_MS = 3000;
/**
 * A window silent this long is taken as gone and its chart comes back. Long enough for a new
 * window to load the app and answer (it says `here` before connecting), and for a busy one to answer
 * a ping or two late.
 */
export const STALE_MS = 10_000;

export const CHANNEL_NAME = "sw-chart-windows";

/** Where this device keeps which of a panel's slots are out in their own windows. */
export const detachedKey = (kind: PanelKind): string => `${kind === "practice" ? "sw-practice" : "sw-dash"}:detached`;

/** A chart window's view as it closes, put back into its cell. */
export interface ChartView {
  symbol: string;
  timeframe: string;
}

export type WindowMessage =
  | { t: "ping"; kind: PanelKind }
  | { t: "close"; kind: PanelKind; slot: number }
  | { t: "here"; kind: PanelKind; slot: number; fresh?: boolean }
  | ({ t: "bye"; kind: PanelKind; slot: number } & Partial<ChartView>);

const isSlot = (n: unknown): n is number => typeof n === "number" && Number.isInteger(n) && n >= 0 && n < MAX_SLOTS;

/** A stored list, cleaned: whole slot numbers in range, each once, in order. Anything else is empty. */
export function parseDetached(raw: unknown): number[] {
  let v = raw;
  if (typeof v === "string") {
    try {
      v = JSON.parse(v);
    } catch {
      return [];
    }
  }
  if (!Array.isArray(v)) return [];
  return [...new Set(v.filter(isSlot))].sort((a, b) => a - b);
}

export const withDetached = (list: readonly number[], slot: number): number[] => (isSlot(slot) ? parseDetached([...list, slot]) : [...list]);
export const withoutDetached = (list: readonly number[], slot: number): number[] => list.filter((s) => s !== slot);

/** A message from another window, checked (the channel is same-origin, but its content is still untrusted data). */
export function parseWindowMessage(raw: unknown): WindowMessage | null {
  if (!raw || typeof raw !== "object") return null;
  const m = raw as Record<string, unknown>;
  const kind = m.kind === "dashboard" || m.kind === "practice" ? m.kind : null;
  if (!kind) return null;
  if (m.t === "ping") return { t: "ping", kind };
  if (!isSlot(m.slot)) return null;
  if (m.t === "close") return { t: "close", kind, slot: m.slot };
  if (m.t === "here") return { t: "here", kind, slot: m.slot, fresh: m.fresh === true };
  if (m.t === "bye") {
    const symbol = typeof m.symbol === "string" && /^[A-Z][A-Z0-9.-]{0,9}$/.test(m.symbol) ? m.symbol : undefined;
    const timeframe = typeof m.timeframe === "string" && m.timeframe.length <= 8 ? m.timeframe : undefined;
    return { t: "bye", kind, slot: m.slot, symbol, timeframe };
  }
  return null;
}

export interface WindowChannel {
  post(m: WindowMessage): void;
  listen(cb: (m: WindowMessage) => void): () => void;
}

/** The page's channel, or null where BroadcastChannel is missing (the list still persists; liveness falls back to the shell's close report). */
export function browserChannel(): WindowChannel | null {
  if (typeof BroadcastChannel === "undefined") return null;
  const ch = new BroadcastChannel(CHANNEL_NAME);
  return {
    post: (m) => ch.postMessage(m),
    listen: (cb) => {
      const on = (e: MessageEvent) => {
        const m = parseWindowMessage(e.data);
        if (m) cb(m);
      };
      ch.addEventListener("message", on);
      return () => ch.removeEventListener("message", on);
    },
  };
}

export interface DetachEnv {
  storage: Pick<Storage, "getItem" | "setItem"> | null;
  channel: WindowChannel | null;
  now: () => number;
  /** A window closed and named what it showed: put that back into the slot. */
  onReturn?: (slot: number, view: Partial<ChartView>) => void;
  /** Close slot `slot`'s window from this side too (the desktop shell's command; a browser window this page opened). */
  closeWindow?: (slot: number) => void;
}

export interface DetachStore {
  get(): readonly number[];
  subscribe(cb: () => void): () => void;
  /** A window for `slot` opened: its cell becomes the placeholder. */
  detach(slot: number): void;
  /** Bring back: the cell shows the chart again and the window is asked to close. */
  bringBack(slot: number): void;
  /** A window said goodbye (its pagehide, or the shell's close report). */
  closed(slot: number, view?: Partial<ChartView>): void;
  /** Pings the windows and takes back the slots whose window stopped answering. Run every PING_MS while any is out. */
  tick(): void;
  /** Another window of this page changed the stored list (the `storage` event). */
  reload(): void;
  dispose(): void;
}

/**
 * One panel's detached slots on this device, persisted, and kept honest by the windows' messages.
 * Pure of the DOM (storage, channel and clock come in), so the rules are tested in detach.test.ts.
 */
export function createDetachStore(kind: PanelKind, env: DetachEnv): DetachStore {
  const key = detachedKey(kind);
  const read = (): number[] => {
    try {
      return parseDetached(env.storage?.getItem(key) ?? null);
    } catch {
      return [];
    }
  };
  let list: readonly number[] = read();
  // When each slot's window was last heard from; a slot read from storage counts from now, so a
  // window that is still open after a dashboard reload has STALE_MS to answer the first ping.
  const seen = new Map<number, number>(list.map((s) => [s, env.now()]));
  // Slots brought back here: their window's late `here` (an answer to a ping crossing the close)
  // must not pull them out again.
  const recalled = new Map<number, number>();
  const listeners = new Set<() => void>();
  const set = (next: readonly number[]) => {
    if (next.length === list.length && next.every((s, i) => s === list[i])) return;
    list = next;
    try {
      env.storage?.setItem(key, JSON.stringify(list));
    } catch {
      // Private mode or a full quota: the list lasts for this visit only.
    }
    listeners.forEach((l) => l());
  };

  const detach = (slot: number) => {
    if (!isSlot(slot)) return;
    recalled.delete(slot);
    seen.set(slot, env.now());
    set(withDetached(list, slot));
  };
  const attach = (slot: number) => {
    seen.delete(slot);
    set(withoutDetached(list, slot));
  };
  // A window's goodbye. After Bring back the slot is already in, but the goodbye's ticker and
  // timeframe still count: they are the window's last word, even if settings sync is offline.
  const closed = (slot: number, view?: Partial<ChartView>) => {
    const out = list.includes(slot);
    if (!out && !recalled.has(slot)) return;
    recalled.delete(slot);
    if (out) {
      attach(slot);
      env.closeWindow?.(slot);
    }
    if (view && (view.symbol || view.timeframe)) env.onReturn?.(slot, view);
  };

  const unlisten = env.channel?.listen((m) => {
    if (m.kind !== kind || m.t === "ping" || m.t === "close") return;
    if (m.t === "bye") return closed(m.slot, { symbol: m.symbol, timeframe: m.timeframe });
    // `here`: the window is alive. A fresh one (just opened, or reloaded) claims its slot even if
    // this page had taken it back meanwhile; a stale answer after Bring back does not.
    const recalledAt = recalled.get(m.slot);
    if (list.includes(m.slot)) seen.set(m.slot, env.now());
    else if (m.fresh && (recalledAt === undefined || env.now() - recalledAt > PING_MS)) detach(m.slot);
  });

  return {
    get: () => list,
    subscribe: (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    detach,
    bringBack: (slot) => {
      if (!list.includes(slot)) return;
      recalled.set(slot, env.now());
      attach(slot);
      env.channel?.post({ t: "close", kind, slot });
      env.closeWindow?.(slot);
    },
    closed,
    tick: () => {
      if (list.length === 0) return;
      const now = env.now();
      // Without a channel nothing can answer: only the shell's close report or Bring back return a chart.
      if (env.channel) for (const s of list) if (now - (seen.get(s) ?? now) > STALE_MS) attach(s);
      env.channel?.post({ t: "ping", kind });
    },
    reload: () => {
      const next = read();
      for (const s of next) if (!seen.has(s)) seen.set(s, env.now());
      set(next);
    },
    dispose: () => unlisten?.(),
  };
}
