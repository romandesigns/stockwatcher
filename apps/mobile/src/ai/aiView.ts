import type { AiCalibWire, AiPanelMessage, AiPickState, AiPickWire, AiState } from "@stockwatcher/shared";

// Display-only helpers for the AI picks panel (owner, 2026-12-16). The server computes every
// number (shared/ai.ts); these only decide how what it sent is laid out: which block shows, how
// wide a bar is drawn, which tone a week mark takes. No odds, outcomes or stats are derived here.

/** Rows on the dashboard's minimized card (the server's `top` is ≤ 5 already). */
export const AI_CARD_ROWS = 5;

/** What the panel shows: nothing (no server support / no frame yet), the empty note, or picks. */
export type AiBlock = { kind: "hidden" } | { kind: "empty"; text: string; why: string } | { kind: "picks"; top: AiPickWire[] };

export function aiBlock(s: AiState): AiBlock {
  const p = s.panel;
  if (!s.available || !p) return { kind: "hidden" };
  // A connection without a live model (b-good off, replay) gets `live: false` and a reason.
  if (!p.live) return { kind: "empty", text: "No edge right now", why: p.why ?? "The model is not running on this market." };
  const top = (p.top ?? []).slice(0, AI_CARD_ROWS);
  if (top.length === 0) return { kind: "empty", text: p.empty?.text ?? "No edge right now", why: p.empty?.why ?? "" };
  return { kind: "picks", top };
}

/** A 0..1 bar width for a probability or rate the server sent (unknown draws nothing). */
export function aiFill(v: number | null | undefined): number {
  return typeof v === "number" && Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0;
}

/** A week mark's tone: status colours carry meaning (hit, miss); the rest stay neutral. */
export function aiMarkTone(m: AiPickState): "good" | "critical" | "neutral" {
  return m === "hit" ? "good" : m === "miss" ? "critical" : "neutral";
}

/**
 * The model's version tag ("v1") and its tooltip, as the server sends them (`model.label`,
 * `model.tooltip`; null against a server that does not send a label yet).
 */
export function aiModelTag(p: AiPanelMessage | null): { label: string; tooltip: string } | null {
  const m = p?.model as { label?: unknown; tooltip?: unknown } | undefined;
  if (!m || typeof m.label !== "string" || !m.label) return null;
  return { label: m.label, tooltip: typeof m.tooltip === "string" ? m.tooltip : "" };
}

/** The day change's tone: up good, down critical, unknown/flat neutral. */
export function aiChgTone(chg: number | null | undefined): "good" | "critical" | "neutral" {
  if (typeof chg !== "number" || !Number.isFinite(chg) || chg === 0) return "neutral";
  return chg > 0 ? "good" : "critical";
}

/** Today's earlier picks: the ones not already shown as a top card, newest first (server order). */
export function aiEarlier(p: AiPanelMessage | null): AiPickWire[] {
  if (!p?.picks) return [];
  const shown = new Set((p.top ?? []).map((t) => `${t.symbol}:${t.at_ns}`));
  return p.picks.filter((x) => !shown.has(`${x.symbol}:${x.at_ns}`));
}

/** A finished pick's outcome word. */
export function aiStateLabel(s: AiPickState): string {
  return s === "hit" ? "Hit" : s === "miss" ? "Missed" : s === "flat" ? "Flat" : s === "open" ? "Open" : "—";
}

/** The pick to show in the sheet: the newest frame's copy of it, else the one tapped. */
export function aiFindPick(p: AiPanelMessage | null, tapped: AiPickWire | null): AiPickWire | null {
  if (!tapped) return null;
  const all = [...(p?.top ?? []), ...(p?.picks ?? [])];
  return all.find((x) => x.symbol === tapped.symbol && x.at_ns === tapped.at_ns) ?? tapped;
}

/** Calibration columns to draw, all five even when a bucket is still empty. */
export function aiCalibCols(calib: readonly AiCalibWire[] | undefined): { c: AiCalibWire; said: number; happened: number; known: boolean }[] {
  return (calib ?? []).map((c) => ({ c, said: aiFill(c.said), happened: aiFill(c.happened), known: c.n > 0 && typeof c.happened === "number" }));
}
