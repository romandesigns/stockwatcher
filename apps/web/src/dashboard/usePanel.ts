import { PANEL_KEYS, type PanelActions, type PanelKind, type PanelState } from "@stockwatcher/app-state";
import { useApp } from "../state/store.ts";

/**
 * One multi-chart panel from the app store (app-state PanelKind): its synced document, this
 * device's selection, and its actions. The live dashboard and the practice page read theirs
 * through this, so both behave alike and never touch each other's state.
 */
export function usePanel(kind: PanelKind): { panel: PanelState; selected: number; selection: readonly number[]; actions: PanelActions } {
  const k = PANEL_KEYS[kind];
  const panel = useApp((s) => s[k.panel]);
  const selected = useApp((s) => s[k.selected]);
  const selection = useApp((s) => s[k.selection]);
  const actions = useApp((s) => s.panels[kind]);
  return { panel, selected, selection, actions };
}

/** Which charts the next ticker loads into, in words: all of them while linked, else the selection. */
export function selectionLabel(panel: PanelState, selection: readonly number[], selected: number): string {
  if (panel.linked) return "All charts linked";
  const chosen = [...selection].filter((i) => i < panel.count).sort((a, b) => a - b);
  return chosen.length > 1 ? `Charts ${chosen.map((i) => i + 1).join(", ")} selected` : `Chart ${selected + 1} selected`;
}
