// The app's two palettes (owner, 2026-12-06: "build light mode now", with the visual-rows design
// canvas's proposed light tokens) and the theme setting. Both keep the 60/30/10 shape:
//   60  bg / bgPanel / bgRow / bgRaised   quiet dominant surfaces
//   30  text / textDim / textFaint        structure and body text
//   10  accent                            primary action, active state, focus
// good / warning / critical / flame are status hues and are never the only carrier of meaning
// (glyphs.ts: side and shape carry direction).
//
// The web's tokens are CSS custom properties (apps/web/src/index.css, `:root` dark and
// `[data-theme="light"]`); the phone reads these objects (apps/mobile/src/theme.ts). The web test
// apps/web/src/theme.test.ts keeps the CSS equal to these values.

export interface Palette {
  bg: string;
  bgPanel: string;
  bgRow: string;
  bgRaised: string;
  border: string;
  text: string;
  textDim: string;
  textFaint: string;
  accent: string;
  accentFg: string;
  /** Panel titles: the accent mixed 62 % toward the text. */
  heading: string;
  good: string;
  goodBg: string;
  warning: string;
  warningBg: string;
  flame: string;
  critical: string;
  criticalBg: string;
}

export const DARK_PALETTE: Palette = {
  bg: "#0f1216",
  bgPanel: "#151a20",
  bgRow: "#1c222a",
  bgRaised: "#272e38",
  border: "#262d36",
  text: "#e4e8ed",
  textDim: "#98a2ae",
  textFaint: "#66707c",
  accent: "#8b9cff",
  accentFg: "#0f1216",
  heading: "#adb9f8",
  good: "#3fb97a",
  goodBg: "rgba(63, 185, 122, 0.14)",
  warning: "#e0a63a",
  warningBg: "rgba(224, 166, 58, 0.14)",
  flame: "#ff8a3d",
  critical: "#f0645c",
  criticalBg: "rgba(240, 100, 92, 0.14)",
};

/**
 * Light (the canvas's proposal, approved 2026-12-06): the page a soft grey, panels lighter, rows
 * white, so the surface steps still separate regions without borders; the status hues darkened
 * enough to read on white.
 */
export const LIGHT_PALETTE: Palette = {
  bg: "#e9edf1",
  bgPanel: "#f4f6f8",
  bgRow: "#ffffff",
  bgRaised: "#dfe4ea",
  border: "#d3d9e0",
  text: "#151a20",
  textDim: "#55606c",
  textFaint: "#858e99",
  accent: "#4f5fd6",
  accentFg: "#ffffff",
  heading: "#394591",
  good: "#1f8f57",
  goodBg: "rgba(31, 143, 87, 0.12)",
  warning: "#b7791f",
  warningBg: "rgba(183, 121, 31, 0.14)",
  flame: "#e0661a",
  critical: "#d1453b",
  criticalBg: "rgba(209, 69, 59, 0.12)",
};

/** The theme setting (synced, app-state APP_NS.theme): follow the system, or force one. */
export type ThemePref = "system" | "dark" | "light";
export type ThemeName = "dark" | "light";

export const THEME_PREFS: readonly ThemePref[] = ["system", "dark", "light"];
export const DEFAULT_THEME_PREF: ThemePref = "system";

export function parseThemePref(raw: unknown): ThemePref {
  return raw === "dark" || raw === "light" || raw === "system" ? raw : DEFAULT_THEME_PREF;
}

/** The theme to draw: the setting, or the system's when it follows the system. */
export function resolveTheme(pref: ThemePref, systemDark: boolean): ThemeName {
  return pref === "system" ? (systemDark ? "dark" : "light") : pref;
}

export const paletteFor = (theme: ThemeName): Palette => (theme === "light" ? LIGHT_PALETTE : DARK_PALETTE);

