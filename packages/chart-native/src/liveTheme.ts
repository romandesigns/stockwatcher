import { DEFAULT_CHART_THEME, LIGHT_CHART_THEME, type ChartTheme } from "@stockwatcher/chart-core";
import { useSyncExternalStore } from "react";

// The phone's live theme (owner, 2026-12-06: light mode, System / Dark / Light). One source for
// the chart package and the app: the app resolves the synced setting against the OS appearance
// and calls setLiveTheme; everything else reads from here.
//
// Why proxies rather than a palette prop on every component: the palette was a set of constants
// captured in ~50 modules, most of them in module-level StyleSheet.create. `themed(make)` keeps
// those modules' shape (`styles.row`, `UI.text`, `TONE[tone]`) but re-runs `make` the first time
// it is read after a theme change, so a value read during render is always the current theme's.
// A component re-renders on a change by calling useThemeVersion() (a memoised or navigator-held
// component would otherwise keep the old colours until something else re-rendered it).

/** The chart package's own palette names (the app's `colors` uses the shared Palette names). */
export interface UiPalette {
  bg: string;
  panel: string;
  row: string;
  raised: string;
  /** The web's --border: a muted line, used only where the owner approved one (the Drawing tab's toolbox preview). */
  border: string;
  text: string;
  textDim: string;
  textFaint: string;
  accent: string;
  accentFg: string;
  /** Accent-tinted text on an accent wash (count chips, the armed state): lighter in dark, deeper in light. */
  accentText: string;
  good: string;
  critical: string;
  warning: string;
  /** The dimmer behind a sheet (the canvas's detail sheet: black in dark, a blue-grey veil in light). */
  scrim: string;
}

export const DARK_UI: UiPalette = {
  bg: "#0f1216",
  panel: "#151a20",
  row: "#1c222a",
  raised: "#272e38",
  border: "#262d36",
  text: "#e4e8ed",
  textDim: "#98a2ae",
  textFaint: "#66707c",
  accent: "#8b9cff",
  accentFg: "#0f1216",
  accentText: "#c3cbff",
  good: "#3fb97a",
  critical: "#f0645c",
  warning: "#e0a63a",
  scrim: "rgba(0, 0, 0, 0.45)",
};

/** The light tokens (shared palette.ts LIGHT_PALETTE) under the chart package's names. */
export const LIGHT_UI: UiPalette = {
  bg: "#e9edf1",
  panel: "#f4f6f8",
  row: "#ffffff",
  raised: "#dfe4ea",
  border: "#d3d9e0",
  text: "#151a20",
  textDim: "#55606c",
  textFaint: "#858e99",
  accent: "#4f5fd6",
  accentFg: "#ffffff",
  accentText: "#3d4bc0",
  good: "#1f8f57",
  critical: "#d1453b",
  warning: "#b7791f",
  scrim: "rgba(20, 30, 45, 0.3)",
};

export interface LiveTheme {
  dark: boolean;
  ui: UiPalette;
  chart: ChartTheme;
  /** Bumped on every change: what `themed` and useThemeVersion key on. */
  version: number;
}

let state: LiveTheme = { dark: true, ui: DARK_UI, chart: DEFAULT_CHART_THEME, version: 0 };
const listeners = new Set<() => void>();

export const liveTheme = (): LiveTheme => state;

/** Switches every themed value to the dark or light set and re-renders the subscribed components. */
export function setLiveTheme(dark: boolean): void {
  if (state.dark === dark) return;
  state = { dark, ui: dark ? DARK_UI : LIGHT_UI, chart: dark ? DEFAULT_CHART_THEME : LIGHT_CHART_THEME, version: state.version + 1 };
  for (const l of listeners) l();
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** Re-renders the calling component when the theme changes; returns the version. */
export function useThemeVersion(): number {
  return useSyncExternalStore(subscribe, () => state.version, () => state.version);
}

/** The live chart theme (Skia candle chart, session timeline, sheets' swatches). */
export function useChartTheme(): ChartTheme {
  useThemeVersion();
  return state.chart;
}

/** True while the light theme is shown. */
export function useIsLight(): boolean {
  useThemeVersion();
  return !state.dark;
}

/**
 * An object (a StyleSheet, a tone map, a palette) that is rebuilt by `make` on its first read after
 * each theme change. Reads, `in`, spreads and Object.keys all see the current theme's object.
 */
export function themed<T extends object>(make: () => T): T {
  let at = -1;
  let cur: T | null = null;
  const now = (): T => {
    if (cur === null || at !== state.version) {
      cur = make();
      at = state.version;
    }
    return cur;
  };
  return new Proxy({} as T, {
    get: (_t, k) => Reflect.get(now(), k),
    has: (_t, k) => Reflect.has(now(), k),
    ownKeys: () => Reflect.ownKeys(now()),
    getOwnPropertyDescriptor: (_t, k) => {
      const d = Reflect.getOwnPropertyDescriptor(now(), k);
      return d ? { ...d, configurable: true } : undefined;
    },
  });
}

/** The chart package's palette, always the current theme's (see `themed`). */
export const UI: UiPalette = themed(() => state.ui);
