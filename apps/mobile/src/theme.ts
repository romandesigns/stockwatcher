import { ICON_SECONDARY_OPACITY } from "@stockwatcher/chart-core";
import { liveTheme, themed } from "@stockwatcher/chart-native";
import { paletteFor, type Palette } from "@stockwatcher/shared";
import { Platform } from "react-native";

// Design tokens, mirroring apps/web/src/index.css `:root`. Change both
// together so web, desktop and mobile read as one product.
//
// 60/30/10 (workspace rule):
//   60  bg / bgPanel / bgRow         quiet dominant neutrals
//   30  text* / border               structure and body text
//   10  accent                       primary action, active state, focus.
//       Never a background or body text, so it keeps meaning "look here".
// good/warning/critical are status colours, always paired with a word.
// Dark and light (owner, 2026-12-06): the values are @stockwatcher/shared palette.ts's
// DARK_PALETTE / LIGHT_PALETTE; `colors` is LIVE, always the current theme's (chart-native
// liveTheme.ts `themed`). Read it during render, in a component that calls useThemeVersion()
// (or usePalette()), and wrap module-level style sheets and tone maps in `themed(() => ...)`, so
// a theme change reaches every screen without a reload.

export const colors: Palette = themed(() => paletteFor(liveTheme().dark ? "dark" : "light"));

/**
 * Android's system navigation bar under the app (ui/SystemNavBar.tsx): the tab bar's surface
 * (bgPanel) one step lighter, which is the row surface: #1c222a dark, #ffffff light (owner,
 * 2026-12-16: "the same colour as the tab bar but a little lighter"). Follows the theme; the bar's
 * buttons are drawn light on the dark band and dark on the light one.
 */
export const systemNavBar = (): string => colors.bgRow;

/** iOS draws its keyboard light or dark; it follows the app's theme, not only the OS setting. */
export const keyboardAppearance = (): "dark" | "light" => (liveTheme().dark ? "dark" : "light");

// Duotone icons (web: --icon-primary / --icon-secondary). Every icon is
// chart-native's <Icon>, drawn from chart-core's shared definitions: primary
// is the colour passed in (the state's text colour; accent only where a state
// spends it), secondary the same colour at this opacity.
export const icon = {
  secondaryOpacity: ICON_SECONDARY_OPACITY,
} as const;

// Compact spacing (owner preference): enough room to breathe, no more.
export const space = {
  xs: 4,
  sm: 8,
  md: 12,
  lg: 16,
  xl: 24,
} as const;

export const radius = {
  sm: 4,
  md: 6,
  lg: 8,
} as const;

// Font family names as embedded by the expo-font config plugin
// (app.config.ts): Android uses the file name without extension, iOS the
// font's PostScript name.
export const fonts = {
  regular: Platform.select({ ios: "Geist-Regular", default: "Geist_400Regular" }),
  semibold: Platform.select({ ios: "Geist-SemiBold", default: "Geist_600SemiBold" }),
} as const;

export const type = {
  body: { fontFamily: fonts.regular, fontSize: 15, lineHeight: 21 },
  title: { fontFamily: fonts.semibold, fontSize: 20, lineHeight: 26 },
} as const;
