// The dashboard's hide-when-empty rule (owner, 2026-10-22: "If a panel has 0 items then we hide
// the panel", then "hide empty SECTIONS inside a panel too"). One definition of "items" per panel,
// shared by the web and the phone so they never disagree about what is shown.
//
// A panel's items are its last KNOWN rows: while a socket is reconnecting the channels keep the
// last frame (marked not connected), so a panel that had rows stays up, dimmed, instead of
// flashing out and back in. Off, not yet known and empty are all "0 items": nothing is drawn, no
// "Connecting…" or quiet line.

import { groupDetections, type DetectionState } from "./detection.ts";
import { isBurstRow, isShownRocketRow, type RocketState } from "./rocket.ts";
import type { RossState } from "./ross.ts";

/** The HOD Momentum scanner's rows today, unfiltered (a server that filters sends the count): the category menu narrows what is listed but never hides the panel. */
export function hodItemCount(s: import("./hod.ts").HodState): number {
  return s.enabled ? (s.total ?? s.rows.length) : 0;
}

/** The Ross Panel's rows (its five-pillar members). */
export function rossItemCount(s: RossState): number {
  // Near-qualifying rows count too (owner, 2026-11-22): a panel with none at 5/5 but stocks only
  // missing evidence is not empty, it is the case worth seeing.
  return s.enabled === true ? (s.panel?.rows.length ?? 0) + (s.readiness?.near?.length ?? 0) : 0;
}

/** Runners' two sections: buying bursts and the strategy's flags. Each is hidden at 0. */
export function rocketSectionCounts(s: RocketState): { bursts: number; flags: number } {
  if (s.enabled !== true || !s.panel) return { bursts: 0, flags: 0 };
  const rows = s.panel.rows.filter(isShownRocketRow);
  const bursts = rows.filter(isBurstRow).length;
  return { bursts, flags: rows.length - bursts };
}

export function rocketItemCount(s: RocketState): number {
  const c = rocketSectionCounts(s);
  return c.bursts + c.flags;
}

/**
 * Signals' two views, Active (developing) and Recent (resolved), unfiltered: the panel's own
 * default rows. The user's filters narrow what is listed but never hide the panel (its filter
 * controls are how they are cleared).
 */
export function detectionViewCounts(s: DetectionState): { active: number; recent: number } {
  if (s.enabled !== true || !s.snapshot) return { active: 0, recent: 0 };
  return { active: groupDetections(s.snapshot, "all", false).length, recent: groupDetections(s.snapshot, "all", true).length };
}

export function detectionItemCount(s: DetectionState): number {
  const c = detectionViewCounts(s);
  return c.active + c.recent;
}

/**
 * The view Signals shows: the one picked while it has rows, else the other. The Active / Recent
 * toggle is drawn only while both have rows (`showToggle`).
 */
export function detectionView(pickedRecent: boolean, c: { active: number; recent: number }): { recent: boolean; showToggle: boolean } {
  const showToggle = c.active > 0 && c.recent > 0;
  if (showToggle) return { recent: pickedRecent, showToggle };
  return { recent: c.active === 0 && c.recent > 0, showToggle };
}

/**
 * The dashboard's panels (owner, 2026-10-30 wireframe, web and desktop): a right column beside the
 * charts with **Favorites, Signals, Top Gainers** stacked (no tabs), and a full-width bottom row
 * under both with **Ross Panel, Runners, Halt watcher, Hot stocks** side by side. This is the default
 * arrangement (the owner can swap panels, {@link PanelOrder}); a panel shows only while it has items,
 * and a group with none closes.
 */
export type SidePanel = "opportunities" | "ai" | "favorites" | "signals" | "gainers";
export type BottomPanel = "pending" | "watch" | "ross" | "hod" | "rocket" | "halt" | "hot" | "trades";
export type DashboardPanel = SidePanel | BottomPanel;
export const SIDE_PANELS: readonly SidePanel[] = ["opportunities", "ai", "favorites", "signals", "gainers"];
export const BOTTOM_PANELS: readonly BottomPanel[] = ["pending", "watch", "ross", "hod", "rocket", "halt", "hot", "trades"];

/**
 * Time & sales sits beside the practice charts, not in a group: it cannot be dragged and has no
 * place in {@link PanelOrder}, but it is switched off like the others (owner, 2026-12-27).
 */
export const TAPE_PANEL = "tape";
/** Everything Settings → Panels has a switch for. */
export type SwitchPanel = DashboardPanel | typeof TAPE_PANEL;
export const SWITCH_PANELS: readonly SwitchPanel[] = [TAPE_PANEL, ...SIDE_PANELS, ...BOTTOM_PANELS];

/** Each panel's name, wherever one is written out (its boundary, Settings → Panels). */
export const PANEL_LABEL: Readonly<Record<SwitchPanel, string>> = {
  tape: "Time & sales",
  opportunities: "Opportunities",
  ai: "AI picks",
  favorites: "Favorites",
  signals: "Signals",
  gainers: "Top Gainers",
  pending: "News pending",
  watch: "Pre-open watch",
  ross: "Ross Panel",
  hod: "HOD Momentum",
  rocket: "Runners",
  halt: "Halt watcher",
  hot: "Hot stocks",
  trades: "Trades",
};

/** The two pages laid out with these panels. */
export type PanelPage = "dashboard" | "practice";
/** Panels that exist on one page only: AI picks and the pre-open watch are live, past trades and time & sales are practice. */
const ONE_PAGE: Readonly<Partial<Record<SwitchPanel, PanelPage>>> = { tape: "practice", ai: "dashboard", watch: "dashboard", trades: "practice" };
export function panelOnPage(panel: SwitchPanel, page: PanelPage): boolean {
  return (ONE_PAGE[panel] ?? page) === page;
}

/** The panels of `order` that have items and that the owner did not hide, in that order. */
export function visiblePanels<P extends DashboardPanel>(order: readonly P[], counts: Readonly<Partial<Record<DashboardPanel, number>>>, hidden: readonly string[] = []): P[] {
  return order.filter((p) => (counts[p] ?? 0) > 0 && !hidden.includes(p));
}

// ---- The arrangement -----------------------------------------------------------------------------
// Dropped on a panel of its own group, a panel swaps places with it (owner, 2026-12-26). Dropped in
// the other group it moves there and nothing leaves in return (owner, 2026-12-30: "drag and drop Ross
// panel to the right column where the opportunities panel is … and the other way around").

export type PanelGroupId = "side" | "bottom";
export const PANEL_GROUPS: readonly PanelGroupId[] = ["side", "bottom"];
export const PANEL_GROUP_LABEL: Readonly<Record<PanelGroupId, string>> = { side: "Right column", bottom: "Bottom row" };

/**
 * One page's arrangement: every panel exactly once, in the group and at the place it sits, hidden
 * and empty ones included, so a panel that comes back comes back where it was. Ids are strings: one
 * this build does not know is a newer build's, and keeps its place here so that a swap made on an
 * older client does not lose it. Draw with {@link knownPanels}.
 */
export type PanelOrder = Readonly<Record<PanelGroupId, readonly string[]>>;
const DEFAULT_GROUPS: Readonly<Record<PanelGroupId, readonly DashboardPanel[]>> = { side: SIDE_PANELS, bottom: BOTTOM_PANELS };
export const DEFAULT_PANEL_ORDER: PanelOrder = DEFAULT_GROUPS;
const KNOWN: ReadonlySet<string> = new Set([...SIDE_PANELS, ...BOTTOM_PANELS]);
const MAX_ORDER = 40;

export function knownPanels(ids: readonly string[]): DashboardPanel[] {
  return ids.filter((id): id is DashboardPanel => KNOWN.has(id));
}

/**
 * A stored arrangement read safely: junk falls back to the default, a panel listed twice keeps its
 * first place, and a panel the document does not name (added after it was saved) goes into its
 * default group, after the nearest panel it follows there by default.
 */
export function parsePanelOrder(raw: unknown): PanelOrder {
  const doc = typeof raw === "object" && raw !== null ? (raw as Record<string, unknown>) : {};
  const seen = new Set<string>();
  const read = (g: PanelGroupId): string[] => {
    const ids = Array.isArray(doc[g]) ? (doc[g] as unknown[]) : [];
    const out: string[] = [];
    for (const id of ids.slice(0, MAX_ORDER)) {
      if (typeof id !== "string" || id.length === 0 || id.length > 40 || seen.has(id)) continue;
      seen.add(id);
      out.push(id);
    }
    return out;
  };
  const order = { side: read("side"), bottom: read("bottom") };
  for (const g of PANEL_GROUPS) {
    DEFAULT_GROUPS[g].forEach((id, i) => {
      if (seen.has(id)) return;
      const before = DEFAULT_GROUPS[g].slice(0, i).findLast((p) => order[g].includes(p));
      order[g].splice(before === undefined ? 0 : order[g].indexOf(before) + 1, 0, id);
      seen.add(id);
    });
  }
  return order;
}

/** The arrangement with two panels in each other's place; everything else stays. Unchanged when either is not in it. */
export function swapPanels(order: PanelOrder, a: string, b: string): PanelOrder {
  const has = (id: string) => PANEL_GROUPS.some((g) => order[g].includes(id));
  if (a === b || !has(a) || !has(b)) return order;
  const swap = (ids: readonly string[]) => ids.map((id) => (id === a ? b : id === b ? a : id));
  return { side: swap(order.side), bottom: swap(order.bottom) };
}

/** Where a dropped panel goes: another panel's place (`swap`), or into a group beside `anchor` (none: at its end). */
export type PanelDrop = { swap: string } | { group: PanelGroupId; anchor?: string; after?: boolean };

/** The arrangement after one drop. Unchanged when it makes no sense: an unknown panel, itself as the anchor. */
export function dropPanel(order: PanelOrder, id: string, drop: PanelDrop): PanelOrder {
  if ("swap" in drop) return swapPanels(order, id, drop.swap);
  const { group, anchor, after = false } = drop;
  if (!PANEL_GROUPS.some((g) => order[g].includes(id)) || anchor === id || (anchor !== undefined && !order[group].includes(anchor))) return order;
  const left = { side: order.side.filter((p) => p !== id), bottom: order.bottom.filter((p) => p !== id) };
  const at = anchor === undefined ? left[group].length : left[group].indexOf(anchor) + (after ? 1 : 0);
  return { ...left, [group]: left[group].toSpliced(at, 0, id) };
}

/** Whether two arrangements draw the same: panels this build does not know are left out. */
export function samePanelOrder(a: PanelOrder, b: PanelOrder): boolean {
  return PANEL_GROUPS.every((g) => knownPanels(a[g]).join() === knownPanels(b[g]).join());
}

/**
 * Whether the item at `index` of `count` spans both columns of a two-column grid: the lone last
 * one of an odd count (a single panel included), so a stacked group never ends on an orphan
 * beside a gap.
 */
export function spansPair(index: number, count: number): boolean {
  return count % 2 === 1 && index === count - 1;
}

/**
 * Whether every channel present has said whether it is on (`enabled` no longer null). Until then
 * the dashboard keeps its previous shape rather than growing a panel per channel as each first
 * snapshot lands (or collapsing and reopening when a feed switch resets the channels).
 */
export function panelsSettled(enabled: readonly (boolean | null | undefined)[]): boolean {
  return enabled.every((e) => e !== null);
}
