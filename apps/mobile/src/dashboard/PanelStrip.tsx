import { formatSize } from "@stockwatcher/chart-core";
import { money } from "@stockwatcher/app-state";
import { Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { PANEL_LABEL } from "@stockwatcher/shared";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue, withDelay, withSequence, withTiming } from "react-native-reanimated";

import { usePracticeTrades } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { collapseTiming } from "../motion/transitions";
import { tone } from "../practice/parts";
import { fonts } from "../theme";
import { panelCardWidth, PANEL_CARD_GAP, PANEL_CARD_HEIGHT, STRIP_ORDER, type StripPanel } from "./panelStripModel";
import { PracticePanel, usePracticeCounts } from "./PracticePanels";

/** How long a card stays lit after its count rose. */
const GLOW_MS = 1400;

/**
 * The practice panels on a phone (owner, 2026-12-28, in place of one long "Runners" bar): a card per
 * panel, twice as wide as tall, with its name and how many items it holds now; a tap opens that
 * panel alone in a bottom sheet. A panel with 0 items has no card (owner, 2026-10-22), except
 * Trades, whose sheet also holds the trade options. The cards share the row when they fit; when
 * they do not, the row scrolls sideways and the cut card says there is more. A count that rises
 * lights its card for a moment, so a change is seen without reading every number.
 */
export function PanelStrip({ feed, token, onPick, reducedMotion }: { feed: MobileFeed; token: string | null; onPick: (symbol: string) => void; reducedMotion: boolean }) {
  useThemeVersion();
  const counts = usePracticeCounts(feed);
  const past = usePracticeTrades(feed, token);
  const [width, setWidth] = useState(0);
  const [open, setOpen] = useState(false);
  // Kept while the sheet slides out, so it does not go blank first.
  const [panel, setPanel] = useState<StripPanel>("rocket");
  const total = past?.totals ?? null;
  const shows = (id: StripPanel) => id === "trades" || counts[id] > 0;
  const card = panelCardWidth(width, STRIP_ORDER.filter(shows).length);
  const show = useCallback((id: StripPanel) => {
    setPanel(id);
    setOpen(true);
  }, []);
  const pick = (symbol: string) => {
    setOpen(false);
    onPick(symbol);
  };
  return (
    <>
      <ScrollView
        horizontal
        style={styles.strip}
        showsHorizontalScrollIndicator={false}
        showsVerticalScrollIndicator={false}
        alwaysBounceHorizontal={false}
        onLayout={(e) => setWidth(e.nativeEvent.layout.width)}
        accessibilityLabel="Practice panels"
      >
        {width > 0 &&
          STRIP_ORDER.map((id) => (
            <PanelCard
              key={id}
              id={id}
              shown={shows(id)}
              width={card}
              count={id === "trades" ? (total?.trades ?? 0) : counts[id]}
              result={id === "trades" && total && total.trades > 0 ? total.result : null}
              onOpen={show}
              reducedMotion={reducedMotion}
            />
          ))}
      </ScrollView>
      {/* The panel's own header is the sheet's title; the Halt watcher has none. */}
      <Sheet open={open} onClose={() => setOpen(false)} title={panel === "halt" ? PANEL_LABEL.halt : ""} reducedMotion={reducedMotion}>
        <ScrollView style={styles.sheet} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
          {!shows(panel) && <Text style={styles.empty}>Nothing in {PANEL_LABEL[panel]} right now.</Text>}
          {panel === "trades" && total?.trades === 0 && <Text style={styles.empty}>No practice trades yet. The gear sets the size and the stop.</Text>}
          <PracticePanel id={panel} feed={feed} past={past} onPick={pick} reducedMotion={reducedMotion} alone />
        </ScrollView>
      </Sheet>
    </>
  );
}

const PanelCard = memo(function PanelCard({ id, shown, width, count, result, onOpen, reducedMotion }: { id: StripPanel; shown: boolean; width: number; count: number; result: number | null; onOpen: (id: StripPanel) => void; reducedMotion: boolean }) {
  useThemeVersion();
  // A card that comes or goes opens and closes by its real width, so the others slide, never jump
  // (layout, not a layout transition: on Android those leave taps on stale frames, motion/Collapse).
  const target = shown ? width : 0;
  const w = useSharedValue(target);
  useEffect(() => {
    w.set(reducedMotion ? target : withTiming(target, collapseTiming));
  }, [target, reducedMotion, w]);
  const slot = useAnimatedStyle(() => {
    const p = Math.min(1, w.get() / Math.max(1, width));
    return { width: w.get(), marginRight: PANEL_CARD_GAP * p, opacity: p };
  });
  const glow = useSharedValue(0);
  const last = useRef(count);
  useEffect(() => {
    const rose = count > last.current;
    last.current = count;
    if (rose && !reducedMotion) glow.set(withSequence(withTiming(1, { duration: 160 }), withDelay(GLOW_MS, withTiming(0, { duration: 600 }))));
  }, [count, reducedMotion, glow]);
  const lit = useAnimatedStyle(() => ({ opacity: glow.get() }));
  const label = PANEL_LABEL[id];
  return (
    <Animated.View style={[styles.slot, slot]} pointerEvents={shown ? "auto" : "none"} accessibilityElementsHidden={!shown} importantForAccessibility={shown ? "auto" : "no-hide-descendants"}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${label}, ${count}${result === null ? "" : `, total ${money(result)}`}`}
        accessibilityHint="Opens the panel"
        onPress={() => onOpen(id)}
        style={({ pressed }) => [styles.card, { width }, pressed && { backgroundColor: UI.row }]}
      >
        <Text numberOfLines={1} style={styles.name}>{label}</Text>
        <View style={styles.values}>
          <View>
            <Text style={styles.count}>{formatSize(count)}</Text>
            <Animated.Text style={[styles.count, styles.lit, lit]} importantForAccessibility="no">{formatSize(count)}</Animated.Text>
          </View>
          {result !== null && <Text numberOfLines={1} style={[styles.result, { color: tone(result) }]}>{money(result)}</Text>}
        </View>
      </Pressable>
    </Animated.View>
  );
});

const styles = themed(() => StyleSheet.create({
  strip: { flexGrow: 0, height: PANEL_CARD_HEIGHT },
  slot: { height: PANEL_CARD_HEIGHT, overflow: "hidden", borderRadius: 14 },
  card: { height: PANEL_CARD_HEIGHT, borderRadius: 14, paddingHorizontal: 10, justifyContent: "center", gap: 1, backgroundColor: UI.panel },
  name: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 11, lineHeight: 14 },
  values: { flexDirection: "row", alignItems: "baseline", justifyContent: "space-between", gap: 6 },
  count: { color: UI.text, fontFamily: fonts.semibold, fontSize: 17, lineHeight: 21, fontVariant: ["tabular-nums"] },
  // The same number in the accent, drawn over it while the card is lit.
  lit: { position: "absolute", left: 0, top: 0, color: UI.accentText },
  result: { flexShrink: 1, fontFamily: fonts.regular, fontSize: 11, fontVariant: ["tabular-nums"] },
  sheet: { flexGrow: 0, flexShrink: 1 },
  empty: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 13, paddingVertical: 16 },
}));
