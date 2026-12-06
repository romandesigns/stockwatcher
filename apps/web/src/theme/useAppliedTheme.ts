import { useLayoutEffect, useSyncExternalStore } from "react";
import { useApp } from "../state/store.ts";
import { applyTheme, currentTheme, systemDark } from "./theme.ts";

const subscribeScheme = (cb: () => void) => {
  if (typeof matchMedia !== "function") return () => {};
  const mq = matchMedia("(prefers-color-scheme: light)");
  mq.addEventListener("change", cb);
  return () => mq.removeEventListener("change", cb);
};

/**
 * Keeps <html data-theme> on the synced setting, following the OS appearance live while the
 * setting is System. Rendered once, by the Shell.
 */
export function useAppliedTheme(): void {
  const pref = useApp((s) => s.themePref);
  // Re-render when the OS flips between dark and light.
  const dark = useSyncExternalStore(subscribeScheme, systemDark, () => true);
  useLayoutEffect(() => {
    applyTheme(currentTheme(pref), pref);
  }, [pref, dark]);
}
