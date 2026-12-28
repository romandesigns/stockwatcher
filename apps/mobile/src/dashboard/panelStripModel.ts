import type { DashboardPanel } from "@stockwatcher/shared";
import type { IconName } from "@stockwatcher/chart-core";

/** The practice panels the phone has (AI picks and the pre-open watch are live only). */
export type StripPanel = Exclude<DashboardPanel, "ai" | "watch">;
/** The strip's cards: the panels, and time and sales (it has no count). */
export type StripCard = StripPanel | "tape";

/**
 * Each card's one word and icon, in the strip's order, most used first: Runners, which the one bar
 * used to name, then the owner's trades and what is urgent. The panel's own header has its full name.
 */
export const STRIP_CARDS: readonly { id: StripCard; name: string; icon: IconName }[] = [
  { id: "rocket", name: "Runners", icon: "flame" },
  { id: "trades", name: "Trades", icon: "trades" },
  { id: "halt", name: "Halts", icon: "gauge" },
  { id: "hod", name: "New highs", icon: "spike" },
  { id: "signals", name: "Signals", icon: "bell" },
  { id: "opportunities", name: "Ideas", icon: "trade" },
  { id: "ross", name: "Ross", icon: "check" },
  { id: "gainers", name: "Gainers", icon: "trend" },
  { id: "hot", name: "Hot", icon: "insights" },
  { id: "favorites", name: "Favorites", icon: "star" },
  { id: "pending", name: "News", icon: "news" },
  { id: "tape", name: "Tape", icon: "menu" },
];

export const PANEL_CARD_HEIGHT = 68;
export const PANEL_CARD_GAP = 8;
/** Narrower than this a card is cramped; more than six in a row is a list, not a glance. */
const CARD_MIN = 80;
const MAX_ACROSS = 6;

/**
 * How many cards a row of `row` dp shows and how wide each is: whole cards only, sharing the row
 * equally, so nothing is cut off at the edge. The rest are a swipe away, a row at a time.
 */
export function stripLayout(row: number, cards: number): { across: number; width: number; pages: number } {
  const fit = Math.max(1, Math.min(MAX_ACROSS, Math.floor((row + PANEL_CARD_GAP) / (CARD_MIN + PANEL_CARD_GAP))));
  const across = Math.max(1, Math.min(fit, cards));
  return { across, width: (row + PANEL_CARD_GAP) / across - PANEL_CARD_GAP, pages: Math.max(1, Math.ceil(cards / across)) };
}

/** The page dot for a scroll offset: the end is the last page even when it is not a full row on. */
export function stripPage(offset: number, row: number, content: number, pages: number): number {
  if (pages < 2) return 0;
  if (offset >= content - row - 2) return pages - 1;
  return Math.min(pages - 1, Math.round(offset / (row + PANEL_CARD_GAP)));
}
