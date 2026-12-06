import { parseThemePref, resolveTheme, type ThemeName, type ThemePref } from "@stockwatcher/shared";

// Light mode on the web (owner, 2026-12-06): the synced setting (app-state `themePref`, System by
// default) resolved against the OS appearance, applied as `data-theme` on <html>, where index.css
// swaps the palette. The last setting seen is also kept in this browser (PREF_KEY) so index.html's
// inline script can apply it before the first paint: no dark flash for a light-mode user.

export const PREF_KEY = "sw-theme";

/** The theme-color meta per theme: the page background (the browser's UI around the page). */
const THEME_COLOR: Record<ThemeName, string> = { dark: "#0f1216", light: "#e9edf1" };

export function cachedPref(): ThemePref {
  try {
    return parseThemePref(localStorage.getItem(PREF_KEY));
  } catch {
    return "system";
  }
}

/** The OS asks for dark (no stated preference reads as dark, the app's first look; as index.html). */
export const systemDark = (): boolean => typeof matchMedia !== "function" || !matchMedia("(prefers-color-scheme: light)").matches;

/**
 * Applies a theme to the document. A switch (not the first paint) turns colour transitions on for
 * a moment, so surfaces crossfade instead of flashing; the reduced-motion rule in index.css makes
 * that instant.
 */
export function applyTheme(theme: ThemeName, pref: ThemePref, doc: Document = document): void {
  const root = doc.documentElement;
  const prev = root.dataset.theme;
  try {
    localStorage.setItem(PREF_KEY, pref);
  } catch {
    // Private mode: the synced value still applies once the store loads.
  }
  if (prev === theme) return;
  if (prev) {
    root.classList.add("theme-switching");
    setTimeout(() => root.classList.remove("theme-switching"), 260);
  }
  root.dataset.theme = theme;
  root.style.colorScheme = theme;
  doc.querySelector('meta[name="theme-color"]')?.setAttribute("content", THEME_COLOR[theme]);
}

/** The theme to draw for a setting now. */
export const currentTheme = (pref: ThemePref): ThemeName => resolveTheme(pref, systemDark());
