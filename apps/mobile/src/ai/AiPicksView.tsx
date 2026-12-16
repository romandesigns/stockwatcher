import { Icon, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { aiBucketLabel, aiCountsLine, aiPct, aiPrice, aiSignedPct, type AiChannel, type AiPanelMessage, type AiPickWire } from "@stockwatcher/shared";
import { memo, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import { StarToggle } from "../ui/StarToggle";
import { fonts } from "../theme";
import { openAiPick } from "./AiPickSheet";
import { aiBlock, aiCalibCols, aiEarlier, aiStateLabel } from "./aiView";
import { BetaChip, chgColor, OddsBar, pickA11y, ReasonTile, useAi, VersionTag, WeekMarks } from "./parts";

/** From this width the four picks under the best one sit two by two (the Fold unfolded, tablets). */
const TWO_UP = 600;

/**
 * The full AI picks view (design phone-list-*.png), the dashboard's "AI picks" segment: the model
 * line with its live dot and Beta chip, a card per open top pick (ticker, price, change, reason
 * glyphs, odds bar, a Watch star), the track record (what it said vs what happened, per odds
 * range), this week's marks, today's earlier picks with their outcome, and the framing footer.
 * Every number is the server's (crates/server/src/ai/panel.rs); a card opens the pick's sheet.
 */
export function AiPicksView({ channel }: { channel: AiChannel }) {
  useThemeVersion();
  const state = useAi(channel);
  const block = aiBlock(state);
  const p = state.panel;
  const [width, setWidth] = useState(0);
  const wide = width >= TWO_UP;
  const earlier = aiEarlier(p);
  if (!state.available) {
    return (
      <View style={styles.panel}>
        <Text style={styles.emptyWhy}>This server has no AI picks yet.</Text>
      </View>
    );
  }
  return (
    <View style={styles.panel} onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
      <View style={styles.modelRow}>
        <View style={[styles.liveDot, { backgroundColor: state.connected && p?.live ? UI.good : UI.textFaint }]} />
        <Text style={styles.modelLine}>{!state.connected && p ? "Reconnecting · " : ""}{p?.model?.line ?? (p ? p.model.id : "Connecting…")}</Text>
        <BetaChip />
        <VersionTag panel={p} />
      </View>

      {block.kind === "empty" && (
        <View style={styles.empty}>
          <Icon name="help" color={UI.textFaint} size={16} />
          <Text style={styles.emptyTitle}>{block.text}</Text>
          {!!block.why && <Text style={styles.emptyWhy}>{block.why}</Text>}
        </View>
      )}
      {block.kind === "picks" && (
        <View style={[styles.cards, wide && styles.cardsWide, !state.connected && { opacity: 0.6 }]}>
          {block.top.map((pick, i) => (
            <View key={`${pick.symbol}:${pick.at_ns}`} style={wide && i > 0 ? styles.half : styles.full}>
              <PickCard p={pick} top={i === 0} />
            </View>
          ))}
        </View>
      )}

      {p && <TrackRecord p={p} />}

      {earlier.length > 0 && (
        <View style={styles.earlier}>
          <Text style={styles.sectionTitle}>Earlier today</Text>
          {earlier.map((x) => (
            <EarlierRow key={`${x.symbol}:${x.at_ns}`} p={x} />
          ))}
        </View>
      )}

      <View style={styles.footer}>
        <Icon name="help" color={UI.textFaint} size={13} />
        <Text style={styles.footerText}>Ranks what's moving; not a profit promise.</Text>
      </View>
    </View>
  );
}

const PickCard = memo(function PickCard({ p, top }: { p: AiPickWire; top: boolean }) {
  useThemeVersion();
  const price = aiPrice(p.last);
  const chg = aiSignedPct(p.chg);
  const odds = aiPct(p.prob);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={pickA11y(p, odds, price, chg)}
      accessibilityHint="Shows why it was picked"
      onPress={() => openAiPick(p)}
      style={({ pressed }) => [styles.card, top && styles.cardTop, pressed && { opacity: 0.85 }]}
    >
      {top && <View style={styles.stripe} />}
      <View style={styles.cardMain}>
        <Text style={styles.cardHead} numberOfLines={1}>
          <Text style={styles.symbol}>{p.symbol} </Text>
          <Text style={styles.price}>{price} </Text>
          <Text style={[styles.chg, { color: chgColor(p.chg) }]}>{chg}</Text>
        </Text>
        {p.reasons.length > 0 && (
          <View style={styles.tiles}>
            {p.reasons.map((r) => (
              <ReasonTile key={r.id} reason={r} />
            ))}
          </View>
        )}
      </View>
      <View style={styles.oddsCol}>
        <View style={styles.oddsHead}>
          <Text style={styles.oddsLabel}>odds</Text>
          <Text style={styles.odds}>{odds}</Text>
        </View>
        <OddsBar prob={p.prob} top={top} height={6} />
      </View>
      <View style={styles.star}>
        <StarToggle symbol={p.symbol} size={18} />
      </View>
    </Pressable>
  );
});

function TrackRecord({ p }: { p: AiPanelMessage }) {
  useThemeVersion();
  const cols = aiCalibCols(p.track?.calib);
  const sessions = p.track?.sessions ?? 0;
  return (
    <View style={styles.track}>
      <View style={styles.trackHead}>
        <Text style={styles.sectionTitle}>Track record: when it said X, it happened</Text>
        {sessions > 0 && <Text style={styles.trackMeta}>last {sessions} sessions</Text>}
      </View>
      {cols.length > 0 && (
        <View style={styles.cols}>
          {cols.map(({ c, said, happened, known }) => (
            <View key={c.lo} style={styles.col} accessible accessibilityLabel={`${aiBucketLabel(c)}: happened ${known ? aiPct(c.happened) : "no picks yet"}`}>
              <Text style={styles.colPct}>{known ? aiPct(c.happened) : "—"}</Text>
              <View style={styles.colBox}>
                {known && <View style={[styles.colFill, { height: `${happened * 100}%` }]} />}
                {known && <View style={[styles.colSaid, { bottom: `${said * 100}%` }]} />}
              </View>
              <Text style={styles.colLabel} numberOfLines={2}>
                {aiBucketLabel(c)}
              </Text>
            </View>
          ))}
        </View>
      )}
      <View style={styles.legend}>
        <View style={styles.legendItem}>
          <View style={styles.legendLine} />
          <Text style={styles.legendText}>what it said</Text>
        </View>
        <View style={styles.legendItem}>
          <View style={styles.legendSwatch} />
          <Text style={styles.legendText}>what happened</Text>
        </View>
      </View>
      {p.week && <WeekMarks marks={p.week.marks} counts={aiCountsLine(p.week.counts)} stacked />}
    </View>
  );
}

function EarlierRow({ p }: { p: AiPickWire }) {
  useThemeVersion();
  const tone = p.state === "hit" ? UI.good : p.state === "miss" ? UI.critical : UI.textDim;
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={`${p.symbol}, said ${aiPct(p.prob)}, ${aiStateLabel(p.state)}`} onPress={() => openAiPick(p)} style={({ pressed }) => [styles.earlierRow, pressed && { backgroundColor: UI.raised }]}>
      <Text style={styles.earlierSym}>{p.symbol}</Text>
      <Text style={styles.earlierSaid}>said {aiPct(p.prob)}</Text>
      <Text style={[styles.earlierState, { color: tone }]}>{aiStateLabel(p.state)}</Text>
      <Text style={[styles.earlierRet, { color: chgColor(p.ret) }]}>{aiSignedPct(p.ret)}</Text>
    </Pressable>
  );
}

const styles = themed(() =>
  StyleSheet.create({
    panel: { borderRadius: 14, backgroundColor: UI.panel, paddingVertical: 10, paddingHorizontal: 8, gap: 10 },
    modelRow: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 4, minHeight: 32 },
    liveDot: { width: 7, height: 7, borderRadius: 4 },
    modelLine: { flex: 1, color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular, lineHeight: 16 },
    cards: { gap: 8 },
    cardsWide: { flexDirection: "row", flexWrap: "wrap" },
    full: { width: "100%" },
    // Two by two: half the row less half the gap.
    half: { flexBasis: "48%", flexGrow: 1 },
    card: { flexDirection: "row", alignItems: "center", gap: 12, minHeight: 72, paddingVertical: 12, paddingLeft: 14, paddingRight: 6, borderRadius: 12, backgroundColor: UI.row, overflow: "hidden" },
    cardTop: { backgroundColor: UI.raised },
    stripe: { position: "absolute", left: 0, top: 10, bottom: 10, width: 3, borderRadius: 2, backgroundColor: UI.accent },
    cardMain: { flex: 1, minWidth: 0, gap: 8 },
    cardHead: { fontVariant: ["tabular-nums"] },
    symbol: { color: UI.text, fontSize: 15, fontFamily: fonts.semibold },
    price: { color: UI.text, fontSize: 15, fontFamily: fonts.semibold },
    chg: { fontSize: 14, fontFamily: fonts.regular },
    tiles: { flexDirection: "row", flexWrap: "wrap", gap: 6 },
    oddsCol: { width: "34%", maxWidth: 180, gap: 6 },
    oddsHead: { flexDirection: "row", alignItems: "baseline" },
    oddsLabel: { color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular },
    odds: { marginLeft: "auto", color: UI.text, fontSize: 15, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
    star: { width: 44, height: 44, alignItems: "center", justifyContent: "center" },
    track: { borderRadius: 12, backgroundColor: UI.row, padding: 12, gap: 12 },
    trackHead: { flexDirection: "row", flexWrap: "wrap", alignItems: "baseline", columnGap: 8, rowGap: 2 },
    sectionTitle: { color: UI.textDim, fontSize: 13, fontFamily: fonts.semibold, flexShrink: 1 },
    trackMeta: { marginLeft: "auto", color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular },
    cols: { flexDirection: "row", gap: 6 },
    col: { flex: 1, minWidth: 0, alignItems: "stretch", gap: 6 },
    colPct: { textAlign: "center", color: UI.text, fontSize: 13, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
    colBox: { height: 64, borderRadius: 6, backgroundColor: UI.bg, overflow: "hidden", justifyContent: "flex-end" },
    colFill: { width: "100%", borderRadius: 6, backgroundColor: UI.textFaint },
    colSaid: { position: "absolute", left: 4, right: 4, height: 2, borderRadius: 1, backgroundColor: UI.text },
    colLabel: { textAlign: "center", color: UI.textFaint, fontSize: 10.5, fontFamily: fonts.regular, lineHeight: 14 },
    legend: { flexDirection: "row", flexWrap: "wrap", gap: 16 },
    legendItem: { flexDirection: "row", alignItems: "center", gap: 6 },
    legendLine: { width: 14, height: 2, borderRadius: 1, backgroundColor: UI.text },
    legendSwatch: { width: 10, height: 10, borderRadius: 3, backgroundColor: UI.textFaint },
    legendText: { color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular },
    earlier: { gap: 2, paddingHorizontal: 4 },
    earlierRow: { flexDirection: "row", alignItems: "center", gap: 10, minHeight: 44, paddingHorizontal: 6, borderRadius: 8 },
    earlierSym: { width: 58, color: UI.text, fontSize: 13, fontFamily: fonts.semibold },
    earlierSaid: { flex: 1, color: UI.textDim, fontSize: 12, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
    earlierState: { fontSize: 12, fontFamily: fonts.semibold },
    earlierRet: { width: 64, textAlign: "right", fontSize: 12, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
    empty: { alignItems: "center", gap: 4, paddingVertical: 24, paddingHorizontal: 12 },
    emptyTitle: { color: UI.text, fontSize: 15, fontFamily: fonts.semibold },
    emptyWhy: { color: UI.textDim, fontSize: 13, fontFamily: fonts.regular, textAlign: "center", lineHeight: 18 },
    footer: { flexDirection: "row", alignItems: "center", gap: 6, paddingHorizontal: 4, paddingBottom: 2 },
    footerText: { color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular },
  }),
);
