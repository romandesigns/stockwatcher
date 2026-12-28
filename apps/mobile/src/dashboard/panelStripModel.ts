import type { DashboardPanel } from "@stockwatcher/shared";
import type { IconName } from "@stockwatcher/chart-core";

/** The practice panels the phone has (AI picks and the pre-open watch are live only). */
export type StripPanel = Exclude<DashboardPanel, "ai" | "watch">;
/** The strip's cards: the panels, and time and sales (it has no count). */
export type StripCard = StripPanel | "tape";

/**
 * Each card's icon, by priority (owner, 2026-12-28): what needs a look now (running, near a halt, a
 * new high, a signal), then the owner's own trades, then setups and news, then the lists to browse.
 * A fixed order: cards that swapped places by their counts would move under a thumb.
 */
export const STRIP_CARDS: readonly { id: StripCard; icon: IconName }[] = [
  { id: "rocket", icon: "flame" },
  { id: "halt", icon: "gauge" },
  { id: "hod", icon: "spike" },
  { id: "signals", icon: "bell" },
  { id: "trades", icon: "trades" },
  { id: "opportunities", icon: "trade" },
  { id: "ross", icon: "check" },
  { id: "pending", icon: "news" },
  { id: "gainers", icon: "trend" },
  { id: "hot", icon: "insights" },
  { id: "favorites", icon: "star" },
  { id: "tape", icon: "menu" },
];

export const PANEL_CARD_GAP = 8;
/** The smallest square: room for an icon over a number, and a comfortable target. */
export const PANEL_CARD_MIN = 54;

/**
 * How many square cards a row of `row` dp shows and their side: whole cards only, so nothing is cut
 * off at the edge. The side follows the row, never how many cards there are, so the strip (and the
 * chart above it) keeps its height as panels fill and empty. The rest are a swipe away, a row at a time.
 */
export function stripLayout(row: number, cards: number): { across: number; size: number; pages: number } {
  const across = Math.max(1, Math.floor((row + PANEL_CARD_GAP) / (PANEL_CARD_MIN + PANEL_CARD_GAP)));
  return { across, size: Math.max(PANEL_CARD_MIN, (row + PANEL_CARD_GAP) / across - PANEL_CARD_GAP), pages: Math.max(1, Math.ceil(cards / across)) };
}

/** The page dot for a scroll offset: the end is the last page even when it is not a full row on. */
export function stripPage(offset: number, row: number, content: number, pages: number): number {
  if (pages < 2) return 0;
  if (offset >= content - row - 2) return pages - 1;
  return Math.min(pages - 1, Math.round(offset / (row + PANEL_CARD_GAP)));
}
