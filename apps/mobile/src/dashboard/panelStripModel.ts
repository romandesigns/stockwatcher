import type { DashboardPanel } from "@stockwatcher/shared";

/** The practice panels the phone has (AI picks and the pre-open watch are live only). */
export type StripPanel = Exclude<DashboardPanel, "ai" | "watch">;

/**
 * The strip's order, most used first (the first three or four show without scrolling): Runners,
 * which the one bar used to name, then the owner's trades and what is urgent.
 */
export const STRIP_ORDER: readonly StripPanel[] = ["rocket", "trades", "halt", "hod", "signals", "opportunities", "ross", "gainers", "hot", "favorites", "pending"];

export const PANEL_CARD_HEIGHT = 52;
export const PANEL_CARD_GAP = 6;
/** One to two (owner, 2026-12-28): twice as wide as tall. */
export const PANEL_CARD_WIDTH = PANEL_CARD_HEIGHT * 2;

/** Each card's width in a row of `row` dp: 1:2, or an equal share of the row when they all fit. */
export function panelCardWidth(row: number, cards: number): number {
  if (cards < 1) return PANEL_CARD_WIDTH;
  // Every card keeps its gap after it, the last one's included (it is past the row's end).
  return Math.max(PANEL_CARD_WIDTH, Math.floor((row + PANEL_CARD_GAP) / cards - PANEL_CARD_GAP));
}
