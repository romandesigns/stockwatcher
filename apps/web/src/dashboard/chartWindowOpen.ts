// Opening, focusing and closing a dashboard chart's own window, in a browser (window.open) and in
// the desktop shell (its `chart_window_open` / `chart_window_close` commands, chart_window.rs:
// the shell creates the window from Rust, so the webview keeps `core:default` only, as every
// other shell feature does). Feature-detected, so the same build runs in both.
//
// The window loads this same page with `?popout=chart&kind=…&slot=…&symbol=…` (main.tsx renders
// the one chart instead of the app). The desktop shell cannot be trusted to carry a query string
// on its app URL, so it injects the same three values as `window.__stockwatcherPopout` instead.

import type { PanelKind } from "@stockwatcher/app-state";
import { parseSymbol } from "@stockwatcher/app-state";
import { MAX_SLOTS } from "./chartWindows.ts";

export interface PopoutTarget {
  kind: PanelKind;
  slot: number;
  /** What the cell showed when it popped out: the window's ticker until the slot has its own. */
  symbol: string | null;
}

/** Where on the screens the window opens (CSS pixels, the screen's coordinates). */
export interface WindowRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

type Invoke = (cmd: string, args: Record<string, unknown>) => Promise<unknown>;
const tauriInvoke = (): Invoke | null => {
  if (typeof window === "undefined") return null;
  const t = (window as Window & { __TAURI_INTERNALS__?: { invoke: Invoke } }).__TAURI_INTERNALS__;
  return t ? (cmd, args) => t.invoke(cmd, args) : null;
};

/** The window's name (browser) and label (desktop shell): one window per chart, so a second pop-out focuses it. */
export const chartWindowName = (kind: PanelKind, slot: number): string => `chart-${kind}-${slot}`;

/** The URL a browser window opens: this page, told which chart to show. */
export function chartWindowUrl(target: PopoutTarget, base: string): string {
  const url = new URL(base);
  url.hash = "";
  url.search = "";
  url.searchParams.set("popout", "chart");
  url.searchParams.set("kind", target.kind);
  url.searchParams.set("slot", String(target.slot));
  if (target.symbol) url.searchParams.set("symbol", target.symbol);
  return url.href;
}

/** The chart this page was opened to show, or null for the app itself. The shell's injected values win over the query. */
export function parsePopout(search: string, injected?: unknown): PopoutTarget | null {
  const from = (get: (k: string) => unknown): PopoutTarget | null => {
    if (get("popout") !== "chart") return null;
    const kind = get("kind") === "practice" ? "practice" : get("kind") === "dashboard" ? "dashboard" : null;
    const slot = Number(get("slot"));
    if (!kind || !Number.isInteger(slot) || slot < 0 || slot >= MAX_SLOTS) return null;
    const raw = get("symbol");
    return { kind, slot, symbol: typeof raw === "string" ? parseSymbol(raw) : null };
  };
  if (injected && typeof injected === "object") {
    const o = injected as Record<string, unknown>;
    const t = from((k) => (k === "popout" ? "chart" : k === "slot" ? o.slot : o[k]));
    if (t) return t;
  }
  const q = new URLSearchParams(search);
  return from((k) => q.get(k));
}

/** The page's popout target (main.tsx). */
export function currentPopout(): PopoutTarget | null {
  if (typeof window === "undefined") return null;
  return parsePopout(window.location.search, (window as Window & { __stockwatcherPopout?: unknown }).__stockwatcherPopout);
}

// Browser windows this page opened, so Show window can focus and Bring back can close them. After a
// reload of the dashboard the map is empty: `window.open("", name)` finds the window by name then.
const opened = new Map<string, Window>();

/** A window size for a chart: the cell's size, never smaller than a usable chart, never larger than the screen. */
export function fitWindow(want: { width: number; height: number }, screen: { width: number; height: number }): { width: number; height: number } {
  const clamp = (v: number, lo: number, hi: number) => Math.round(Math.max(Math.min(lo, hi), Math.min(v, hi)));
  return { width: clamp(want.width, 640, screen.width), height: clamp(want.height, 420, screen.height) };
}

export type OpenResult = "opened" | "focused" | "blocked" | "failed";

export async function openChartWindow(target: PopoutTarget, rect: WindowRect): Promise<OpenResult> {
  const name = chartWindowName(target.kind, target.slot);
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const r = await invoke("chart_window_open", { kind: target.kind, slot: target.slot, symbol: target.symbol ?? "", x: rect.x, y: rect.y, width: rect.width, height: rect.height });
      return r === "focused" ? "focused" : "opened";
    } catch (e) {
      console.warn("chart window: the desktop shell refused", e);
      return "failed";
    }
  }
  const known = opened.get(name);
  if (known && !known.closed) {
    known.focus();
    return "focused";
  }
  const features = `popup,width=${Math.round(rect.width)},height=${Math.round(rect.height)},left=${Math.round(rect.x)},top=${Math.round(rect.y)}`;
  // An already open window of that name (this page reloaded since) comes back without being
  // reloaded: an empty URL only finds it. A new one starts blank and is sent to the chart.
  const w = window.open("", name, features);
  if (!w) return "blocked";
  opened.set(name, w);
  let blank = true;
  try {
    blank = w.location.href === "about:blank";
  } catch {
    blank = false; // another origin's page (cannot happen here, but never navigate it)
  }
  if (!blank) {
    w.focus();
    return "focused";
  }
  w.location.href = chartWindowUrl(target, window.location.href);
  w.focus();
  return "opened";
}

/** Brings the chart's window to the front (Show window). False when it could not be found. */
export async function focusChartWindow(kind: PanelKind, slot: number): Promise<boolean> {
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      return (await invoke("chart_window_focus", { kind, slot })) === true;
    } catch {
      return false;
    }
  }
  const name = chartWindowName(kind, slot);
  let w = opened.get(name);
  if (!w || w.closed) {
    // Found by name without navigating; a blank new one means it was gone: close that again.
    const found = window.open("", name);
    if (!found) return false;
    let blank = false;
    try {
      blank = found.location.href === "about:blank";
    } catch {
      blank = false;
    }
    if (blank) {
      found.close();
      return false;
    }
    w = found;
    opened.set(name, w);
  }
  w.focus();
  return true;
}

/** Closes the chart's window from the dashboard's side (Bring back). The window also closes itself on the channel's `close`. */
export function closeChartWindow(kind: PanelKind, slot: number): void {
  const invoke = tauriInvoke();
  if (invoke) {
    void invoke("chart_window_close", { kind, slot }).catch(() => undefined);
    return;
  }
  const name = chartWindowName(kind, slot);
  const w = opened.get(name);
  opened.delete(name);
  if (w && !w.closed) w.close();
}

/** Whether this page runs in the desktop shell. */
export const inDesktopShell = (): boolean => tauriInvoke() !== null;
