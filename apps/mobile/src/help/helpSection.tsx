import type { SettingsSheetSection } from "@stockwatcher/chart-native";

/**
 * Settings → Help (owner, 2026-12-07): a row that closes the sheet and pushes the Help screen
 * (every icon, mark and colour explained). The tab bar has no room for it on the cover screen.
 */
export function helpSection(open: () => void): SettingsSheetSection {
  return { id: "help", label: "Help", icon: "help", description: "Every icon, mark and colour explained.", onOpen: open, render: () => null };
}
