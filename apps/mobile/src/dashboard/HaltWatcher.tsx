import { formatEtTime, formatPrice } from "@stockwatcher/chart-core";
import { themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { bandEtaShort, buildupWithEta, haltRowGlyphs, haltSentence, pressureFreshnessLine, riskPhrase, type PressureCard, type PressureChannel } from "@stockwatcher/shared";
import { memo, useMemo, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import { usePressureBoard, usePressureStatus } from "../feed/hooks";
import { Collapse } from "../motion/Collapse";
import { fonts } from "../theme";
import { Glyph } from "../glyphs/Glyph";
import { useRowPress } from "../glyphs/ValuesSheet";
import { PressureGauge } from "./PressureGauge";

const hhmm = (ms: number) => formatEtTime(ms);
/** "$3.63": the band is an order price, so it reads as one. */
const dollars = (p: number) => `$${formatPrice(p)}`;
const GAP = 6;

function changeText(pct: number): string {
  return `${pct >= 0 ? "+" : ""}${pct.toFixed(2)}%`;
}

/**
 * The phone dashboard's Halt watcher (the web's HaltWatcher; design canvas "Halt Watcher";
 * build-ups since 2026-10-20): only the symbols whose one-sided pressure is rising fast while the
 * price runs at its LULD band (crates/server/src/pressure.rs), at most 6 and usually none, so the
 * row is usually hidden: no cards, no line. The cards are ONE row of mini gauges across the screen (owner,
 * 2026-10-19: "fit them all on a single row"), above the charts. Each cell: the dial filled with
 * the halt risk, the ticker, the band price ("↑ $3.63") and the time to it at this pace ("~2 min";
 * the short cue "+45 · 1.2%↑" when it is not moving toward the band); on a wide cell (the unfolded
 * Fold) the price, the change, the full cue ("+45 in 30s · 1.2% to LULD up") and "↑ $3.63 · ~2 min".
 * The band and the countdown are there to place an order ahead of the halt (owner, 2026-11-03).
 *
 * "Visual, not numeric" (owner, 2026-12-06; shared rowGlyphs.ts haltRowGlyphs, the web's twin):
 * the risk number is off the ring (an end dot marks the reading), the cue and band text became
 * the pressure-rise chevrons (pointing the side's way) and the LULD band wall with the price dot
 * closing in; a halt shows the pause glyph and a ring draining over the 5-minute LULD pause. The
 * order line stays on the cell, always visible (owner, 2026-12-06): the wall glyph with the band
 * price ("$3.63") and, under it, the time to it ("~2 min"); a wide cell has the whole short line
 * "↑ $3.63 · ~2 min". The exact risk, flow and the rest are in the cell's accessible name and its
 * values sheet (press and hold). Tap a cell to open its ticker's chart (the chart modal).
 */
export function HaltWatcher({ channel, onPick, reducedMotion, gap = 0 }: { channel: PressureChannel; onPick: (symbol: string) => void; reducedMotion: boolean; gap?: number }) {
  useThemeVersion();
  const board = usePressureBoard(channel);
  const status = usePressureStatus(channel);
  const freshness = pressureFreshnessLine(status, hhmm);
  const [width, setWidth] = useState(0);
  // Six equal cells, whatever the board holds, so a short board does not stretch two dials wide.
  const cellWidth = width > 0 ? (width - GAP * (SLOTS - 1)) / SLOTS : 0;
  // No build-ups, no row (owner, 2026-10-22: a panel with 0 items is hidden): it opens and closes
  // by its real height, so the cards below slide rather than jump.
  return (
    <Collapse open={board.length > 0} reducedMotion={reducedMotion} gap={gap}>
      <View onLayout={(e) => setWidth(e.nativeEvent.layout.width)} accessibilityLabel={`Halt watcher, ${freshness || "pressure building toward a LULD band"}`}>
        {!!freshness && <Text accessibilityLiveRegion="polite" style={styles.freshness}>{freshness}</Text>}
        <View style={styles.row}>{cellWidth > 0 && board.slice(0, SLOTS).map((c) => <MiniCard key={c.symbol} card={c} width={cellWidth} onPick={onPick} reducedMotion={reducedMotion} stale={!status.connected} freshness={freshness} nowMs={(c.halt ? status.now : undefined) ?? status.asOf} />)}</View>
      </View>
    </Collapse>
  );
}

const SLOTS = 6;

const MiniCard = memo(function MiniCard({ card, width, onPick, reducedMotion, stale, freshness, nowMs }: { card: PressureCard; width: number; onPick: (symbol: string) => void; reducedMotion: boolean; stale: boolean; freshness: string; nowMs: number | null }) {
  useThemeVersion();
  // A stale card's countdown would count from an old pace: the band only.
  const band = useMemo(() => (stale ? { ...card, toBandSecs: undefined } : card), [card, stale]);
  const g = useMemo(() => haltRowGlyphs(band, stale ? null : nowMs, hhmm, dollars), [band, stale, nowMs]);
  const press = useRowPress(card.symbol, () => onPick(card.symbol), g.values, "Halt watcher");
  const halted = card.halt !== undefined;
  const phrase = riskPhrase(card);
  const status = card.halt ? haltSentence(card.halt, hhmm) : `${changeText(card.changePct)} today`;
  // Wide cells (the unfolded Fold) have room for the price and the Δ bar.
  const roomy = width >= 110;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${stale ? `${freshness}. Last known: ` : ""}${card.symbol} ${formatPrice(card.price)}, ${status}, ${phrase}, ${buildupWithEta(band, formatPrice)}`}
      accessibilityHint="Opens its chart. Press and hold for its values"
      {...press}
      style={({ pressed }) => [styles.cell, { width }, stale && { opacity: 0.6 }, pressed && { backgroundColor: UI.row }]}
    >
      {/* A freshness transition resets any interrupted sweep to the authoritative reading. */}
      <PressureGauge key={stale ? "stale" : "live"} value={card.risk} side={card.side} halted={halted} stale={stale} label={`${stale ? `${freshness}. Last known: ` : halted ? "Halted. " : ""}${phrase}`} width={Math.min(width - 8, 120)} reducedMotion={reducedMotion} compact />
      <Text style={styles.symbol} numberOfLines={1} adjustsFontSizeToFit minimumFontScale={0.7}>
        {card.symbol}
      </Text>
      {roomy && (
        <View style={styles.glyphs}>
          <Text style={styles.price}>{formatPrice(card.price)}</Text>
          <Glyph g={g.change} />
        </View>
      )}
      <View style={styles.glyphs}>
        <Glyph g={g.halted} />
        <Glyph g={g.pause} testID="halt-pause" />
        <Glyph g={g.rise} testID="halt-rise" />
      </View>
      {/* The order line (the band price and the time to it): always visible, never behind a hold. */}
      <View style={styles.glyphs} testID="halt-band-line">
        <Glyph g={g.band} testID="halt-band" />
        <Text style={[styles.band, (stale || halted) && styles.bandQuiet]} numberOfLines={1} adjustsFontSizeToFit minimumFontScale={0.75}>
          {roomy ? g.bandText.short : dollars(card.band)}
        </Text>
      </View>
      {!roomy && !!bandEtaShort(band) && (
        <Text style={[styles.eta, (stale || halted) && styles.bandQuiet]} numberOfLines={1}>
          {bandEtaShort(band)}
        </Text>
      )}
    </Pressable>
  );
});

const styles = themed(() => StyleSheet.create({
  freshness: { color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, marginBottom: 4 },
  row: { flexDirection: "row", gap: GAP },
  cell: { alignItems: "center", gap: 1, backgroundColor: UI.panel, borderRadius: 10, paddingTop: 6, paddingBottom: 5, paddingHorizontal: 2 },
  symbol: { color: UI.text, fontSize: 11.5, fontFamily: fonts.semibold, maxWidth: "100%" },
  price: { color: UI.textDim, fontSize: 12, fontVariant: ["tabular-nums"], fontFamily: fonts.regular },
  glyphs: { flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 5, minHeight: 16, maxWidth: "100%" },
  band: { color: UI.text, fontSize: 11, fontVariant: ["tabular-nums"], fontFamily: fonts.regular, flexShrink: 1 },
  eta: { color: UI.textDim, fontSize: 10.5, fontVariant: ["tabular-nums"], fontFamily: fonts.regular },
  bandQuiet: { color: UI.textFaint },
}));
