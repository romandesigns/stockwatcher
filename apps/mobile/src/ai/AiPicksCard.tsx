import { Icon, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { aiCountsLine, aiPct, aiPrice, aiSignedPct, type AiChannel, type AiPickWire } from "@stockwatcher/shared";
import { memo, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import { Collapse } from "../motion/Collapse";
import { fonts } from "../theme";
import { openAiPick } from "./AiPickSheet";
import { aiBlock } from "./aiView";
import { BetaChip, chgColor, OddsBar, pickA11y, ReasonGlyph, SPARKLE, useAi, VersionTag, WeekMarks } from "./parts";

/** Below this card width the reason glyphs give their room to the figures (the Fold's cover screen). */
const GLYPHS_FROM = 300;

/**
 * The dashboard's minimized AI picks card (owner, 2026-12-16; design phone-home-*.png), first in
 * the scroll: up to five of the server's top picks (ticker, price, day change, two reason glyphs,
 * odds with a small bar; the best one on a raised row), then this week's hit/miss squares. "See
 * all" switches the dashboard to the full AI picks view; a row opens that pick's sheet. Live only;
 * hidden against a server without the panel. Beta: attention and ranking, not a profit signal.
 */
export function AiPicksCard({ channel, onSeeAll, reducedMotion, gap = 0 }: { channel: AiChannel; onSeeAll: () => void; reducedMotion: boolean; gap?: number }) {
  useThemeVersion();
  const state = useAi(channel);
  const block = aiBlock(state);
  const p = state.panel;
  const [width, setWidth] = useState(0);
  const stale = !state.connected && block.kind === "picks";
  return (
    <Collapse open={block.kind !== "hidden"} reducedMotion={reducedMotion} gap={gap}>
      <View style={styles.card} accessibilityLabel="AI picks" onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
        <View style={styles.head}>
          <Icon def={SPARKLE} color={UI.text} size={15} />
          <Text accessibilityRole="header" style={styles.title}>
            AI picks
          </Text>
          <BetaChip />
          <VersionTag panel={p} />
          <Pressable accessibilityRole="button" accessibilityLabel="See all AI picks" onPress={onSeeAll} hitSlop={4} style={({ pressed }) => [styles.seeAll, pressed && { backgroundColor: UI.raised }]}>
            <Text style={styles.seeAllText}>See all</Text>
            <Icon name="chevronRight" color={UI.textDim} size={12} />
          </Pressable>
        </View>
        <Text style={styles.sub} numberOfLines={1}>
          odds of +10% before −5% · 30 min
        </Text>
        {stale && (
          <Text accessibilityRole="alert" style={styles.stale}>
            Reconnecting · last known picks
          </Text>
        )}
        {block.kind === "empty" && (
          <View style={styles.empty}>
            <Text style={styles.emptyTitle}>{block.text}</Text>
            {!!block.why && <Text style={styles.emptyWhy}>{block.why}</Text>}
          </View>
        )}
        {block.kind === "picks" && (
          <View style={[styles.rows, stale && { opacity: 0.6 }]}>
            {block.top.map((pick, i) => (
              <PickRow key={`${pick.symbol}:${pick.at_ns}`} p={pick} top={i === 0} glyphs={width === 0 || width >= GLYPHS_FROM} />
            ))}
          </View>
        )}
        {p?.week && <WeekMarks marks={p.week.marks} counts={aiCountsLine(p.week.counts)} stacked={width > 0 && width < 380} />}
      </View>
    </Collapse>
  );
}

const PickRow = memo(function PickRow({ p, top, glyphs }: { p: AiPickWire; top: boolean; glyphs: boolean }) {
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
      style={({ pressed }) => [styles.row, top && { backgroundColor: UI.raised }, pressed && { backgroundColor: top ? UI.row : UI.raised }]}
    >
      <Text style={styles.symbol} numberOfLines={1}>
        {p.symbol}
      </Text>
      <View style={styles.priceCol}>
        <Text style={styles.price}>{price}</Text>
        <Text style={[styles.chg, { color: chgColor(p.chg) }]}>{chg}</Text>
      </View>
      {glyphs && (
        <View style={styles.glyphs}>
          {p.reasons.slice(0, 2).map((r) => (
            <ReasonGlyph key={r.id} id={r.id} />
          ))}
        </View>
      )}
      <View style={styles.oddsCol}>
        <Text style={styles.odds}>{odds}</Text>
        <OddsBar prob={p.prob} top={top} />
      </View>
    </Pressable>
  );
});

const styles = themed(() =>
  StyleSheet.create({
    card: { borderRadius: 14, backgroundColor: UI.panel, paddingVertical: 10, paddingHorizontal: 8, gap: 6 },
    head: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 4, minHeight: 44 },
    title: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
    seeAll: { marginLeft: "auto", flexDirection: "row", alignItems: "center", gap: 4, minHeight: 44, minWidth: 44, paddingHorizontal: 10, borderRadius: 10, justifyContent: "center" },
    seeAllText: { color: UI.textDim, fontSize: 13, fontFamily: fonts.regular },
    sub: { color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, paddingHorizontal: 4, marginTop: -6 },
    stale: { color: UI.warning, fontSize: 11, paddingHorizontal: 4 },
    rows: { gap: 2 },
    row: { flexDirection: "row", alignItems: "center", gap: 10, minHeight: 48, paddingVertical: 6, paddingHorizontal: 8, borderRadius: 10 },
    symbol: { width: 58, color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
    priceCol: { flex: 1, minWidth: 0 },
    price: { color: UI.text, fontSize: 13, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
    chg: { fontSize: 12, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
    glyphs: { flexDirection: "row", alignItems: "center", gap: 8 },
    oddsCol: { width: 64, gap: 4, alignItems: "flex-end" },
    odds: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
    empty: { paddingVertical: 10, paddingHorizontal: 4, gap: 2 },
    emptyTitle: { color: UI.text, fontSize: 13, fontFamily: fonts.semibold },
    emptyWhy: { color: UI.textDim, fontSize: 12, fontFamily: fonts.regular, lineHeight: 16 },
  }),
);
