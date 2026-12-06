import { setLiveTheme, useThemeVersion } from "@stockwatcher/chart-native";
import { DARK_PALETTE, DEFAULT_THEME_PREF, paletteFor, parseThemePref, resolveTheme, type Palette, type ThemeName, type ThemePref } from "@stockwatcher/shared";
import { useLayoutEffect } from "react";
import { useColorScheme } from "react-native";
import * as SystemUI from "expo-system-ui";
import { create } from "zustand";

import { getPreference, setPreference } from "./storage/preferences";

// The phone's theme (owner, 2026-12-06: light mode, System / Dark / Light synced through
// app-state). The synced setting arrives only once the app store has loaded (after sign-in), so
// the last one seen is also kept on this phone (PREF_KEY) and applied at launch, before the first
// screen: no dark flash for a light-mode user. useAppliedTheme (App.tsx) resolves it against the
// OS appearance, live; ThemeSync (SettingsHost) feeds the synced value in.
//
// setTheme applies chart-native's live theme first (so every `themed` sheet, `colors` and `UI`
// read during the re-render is already the new one), then this store's own state.

const PREF_KEY = "theme.pref";

interface ThemeStore {
  theme: ThemeName;
  palette: Palette;
  /** The setting as last known on this phone (cached), until the synced one arrives. */
  pref: ThemePref;
  setTheme(theme: ThemeName): void;
  setPref(pref: ThemePref): void;
}

export const useThemeStore = create<ThemeStore>()((set, get) => ({
  theme: "dark",
  palette: DARK_PALETTE,
  pref: DEFAULT_THEME_PREF,
  setTheme: (theme) => {
    setLiveTheme(theme === "dark");
    set((s) => (s.theme === theme ? s : { theme, palette: paletteFor(theme) }));
  },
  setPref: (pref) => {
    if (get().pref === pref) return;
    set({ pref });
    void setPreference(PREF_KEY, pref).catch(() => {});
  },
}));

/** Reads this phone's cached setting once at launch (a synced value that already arrived wins). */
let primed = false;
export function primeThemePref(): void {
  if (primed) return;
  primed = true;
  const before = useThemeStore.getState().pref;
  void getPreference<unknown>(PREF_KEY)
    .then((raw) => {
      if (raw !== null && useThemeStore.getState().pref === before) useThemeStore.setState({ pref: parseThemePref(raw) });
    })
    .catch(() => {});
}

/** The current palette (re-renders on a theme change, as useThemeVersion does). */
export const usePalette = (): Palette => {
  useThemeVersion();
  return useThemeStore((s) => s.palette);
};

/** The theme to draw for a setting and the OS appearance (unknown reads as dark, the app's first look). */
export const themeFor = (pref: ThemePref, scheme: string | null | undefined): ThemeName => resolveTheme(pref, scheme !== "light");

/**
 * Applies the theme at the app's root: the setting against the OS appearance, followed live. In a
 * layout effect, so a change repaints in the same frame (colours swap; nothing moves).
 */
export function useAppliedTheme(): ThemeName {
  const scheme = useColorScheme();
  const pref = useThemeStore((s) => s.pref);
  const theme = themeFor(pref, scheme);
  useLayoutEffect(() => {
    primeThemePref();
  }, []);
  useLayoutEffect(() => {
    useThemeStore.getState().setTheme(theme);
    // The window behind every screen (keyboard, transitions, an overscroll) in the page colour.
    void SystemUI.setBackgroundColorAsync(paletteFor(theme).bg).catch(() => {});
  }, [theme]);
  return theme;
}
