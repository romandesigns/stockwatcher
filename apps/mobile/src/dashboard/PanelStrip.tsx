import { formatSize, withAlpha, type IconName } from "@stockwatcher/chart-core";
import { money } from "@stockwatcher/app-state";
import { Icon, PressSpring, Sheet, springTo, themed, UI, uiPress, uiSpring, useThemeVersion } from "@stockwatcher/chart-native";
import { PANEL_LABEL } from "@stockwatcher/shared";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { ScrollView, StyleSheet, Text, View, type ScrollViewInstance } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue, withDelay, withSequence, withSpring, withTiming } from "react-native-reanimated";

import { usePracticeTrades } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { tone } from "../practice/parts";
import { colors, fonts } from "../theme";
import { PANEL_CARD_GAP, STRIP_CARDS, stripLayout, stripPage, type StripCard, type StripPanel } from "./panelStripModel";
import { PracticePanel, usePracticeCounts } from "./PracticePanels";

/** How long a card stays lit after its count rose. */
const GLOW_MS = 1400;

/**
 * The practice panels on a phone: a square per panel, its icon over how many items it holds now; a
 * tap opens that panel alone in a bottom sheet, which has its name (owner, 2026-12-28: a card per
 * panel, no labels, 1:1). Only whole cards are shown, five on the Fold's cover screen, and the rest
 * are a swipe away: the first version, wide cards with one cut at the edge, was "too busy, hard to
 * read and boring" (the owner, the same day). A panel with 0 items has no card (owner, 2026-10-22), except Trades, whose
 * sheet also holds the trade options, and time and sales, which counts nothing.
 *
 * Colour only where it says something: the flame of Runners, a halt building (warning), the day's
 * result, and a card whose count just rose, which lights up for a moment.
 */
export function PanelStrip({ feed, token, onPick, onTape, reducedMotion }: { feed: MobileFeed; token: string | null; onPick: (symbol: string) => void; onTape: () => void; reducedMotion: boolean }) {
  useThemeVersion();
  const counts = usePracticeCounts(feed);
  const past = usePracticeTrades(feed, token);
  const [width, setWidth] = useState(0);
  const [open, setOpen] = useState(false);
  // Kept while the sheet slides out, so it does not go blank first.
  const [panel, setPanel] = useState<StripPanel>("rocket");
  const [page, setPage] = useState(0);
  const row = useRef<ScrollViewInstance>(null);
  // Folding or unfolding re-sizes the cards: back to the first page, never left between two.
  useEffect(() => row.current?.scrollTo({ x: 0, animated: false }), [width]);
  const totals = past?.totals ?? null;
  const shows = (id: StripCard) => id === "trades" || id === "tape" || counts[id] > 0;
  const layout = stripLayout(width, STRIP_CARDS.filter((c) => shows(c.id)).length);
  const show = useCallback(
    (id: StripCard) => {
      if (id === "tape") return onTape();
      setPanel(id);
      setOpen(true);
    },
    [onTape],
  );
  const pick = (symbol: string) => {
    setOpen(false);
    onPick(symbol);
  };
  return (
    <View style={styles.strip}>
      <ScrollView
        ref={row}
        horizontal
        // A swipe turns one row of cards, never half of one.
        snapToInterval={width + PANEL_CARD_GAP}
        decelerationRate="fast"
        disableIntervalMomentum
        showsHorizontalScrollIndicator={false}
        showsVerticalScrollIndicator={false}
        alwaysBounceHorizontal={false}
        style={[styles.cards, { height: layout.size }]}
        // Fewer cards than fit stand in the middle, not piled on one side.
        contentContainerStyle={styles.row}
        onLayout={(e) => setWidth(e.nativeEvent.layout.width)}
        scrollEventThrottle={32}
        onScroll={(e) => setPage(stripPage(e.nativeEvent.contentOffset.x, width, e.nativeEvent.contentSize.width, layout.pages))}
        accessibilityLabel="Practice panels"
      >
        {width > 0 &&
          STRIP_CARDS.map((c) => {
            const result = c.id === "trades" && totals && totals.trades > 0 ? totals.result : null;
            return (
              <PanelCard
                key={c.id}
                {...c}
                shown={shows(c.id)}
                size={layout.size}
                count={c.id === "tape" ? null : c.id === "trades" ? (totals?.trades ?? 0) : counts[c.id]}
                result={result}
                onOpen={show}
                reducedMotion={reducedMotion}
              />
            );
          })}
      </ScrollView>
      {/* Where the swipe is. Its room is kept with one page too, so the chart never resizes for it. */}
      <View style={styles.dots} importantForAccessibility="no-hide-descendants" accessibilityElementsHidden>
        {layout.pages > 1 && Array.from({ length: layout.pages }, (_, i) => <View key={i} style={[styles.dot, i === Math.min(page, layout.pages - 1) && styles.dotOn]} />)}
      </View>
      {/* The panel's own header is the sheet's title; the Halt watcher has none. */}
      <Sheet open={open} onClose={() => setOpen(false)} title={panel === "halt" ? PANEL_LABEL.halt : ""} reducedMotion={reducedMotion}>
        <ScrollView style={styles.sheet} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
          {!shows(panel) && <Text style={styles.empty}>Nothing in {PANEL_LABEL[panel]} right now.</Text>}
          {panel === "trades" && totals?.trades === 0 && <Text style={styles.empty}>No practice trades yet. The gear sets the size and the stop.</Text>}
          <PracticePanel id={panel} feed={feed} past={past} onPick={pick} reducedMotion={reducedMotion} alone />
        </ScrollView>
      </Sheet>
    </View>
  );
}

const PanelCard = memo(function PanelCard({ id, icon, shown, size, count, result, onOpen, reducedMotion }: { id: StripCard; icon: IconName; shown: boolean; size: number; count: number | null; result: number | null; onOpen: (id: StripCard) => void; reducedMotion: boolean }) {
  useThemeVersion();
  // A card that comes or goes opens and closes by its real width, so the others slide, never jump
  // (layout, not a layout transition: on Android those leave taps on stale frames, motion/Collapse).
  const target = shown ? size : 0;
  // Time and sales is always there and always last: no gap after it, or the last page cuts a card.
  const last = id === "tape";
  const w = useSharedValue(target);
  useEffect(() => {
    w.set(springTo(target, reducedMotion, target === 0));
  }, [target, reducedMotion, w]);
  const slot = useAnimatedStyle(() => {
    const p = Math.min(1, w.get() / Math.max(1, size));
    return { width: w.get(), marginRight: last ? 0 : PANEL_CARD_GAP * p, opacity: p };
  });
  const glow = useSharedValue(0);
  const pop = useSharedValue(0);
  const before = useRef(count);
  useEffect(() => {
    const rose = count !== null && before.current !== null && count > before.current;
    before.current = count;
    if (!rose || reducedMotion) return;
    glow.set(withSequence(withTiming(1, { duration: 160 }), withDelay(GLOW_MS, withTiming(0, { duration: 600 }))));
    pop.set(withSequence(withTiming(1, uiPress), withSpring(0, uiSpring)));
  }, [count, reducedMotion, glow, pop]);
  // The number swells and springs back as it rises.
  const swell = useAnimatedStyle(() => ({ transform: [{ scale: 1 + pop.get() * 0.18 }] }));
  const lit = useAnimatedStyle(() => ({ opacity: glow.get() }));
  const tint = id === "rocket" ? colors.flame : id === "halt" ? UI.warning : UI.textDim;
  return (
    <Animated.View style={[styles.slot, { height: size }, slot]} pointerEvents={shown ? "auto" : "none"} accessibilityElementsHidden={!shown} importantForAccessibility={shown ? "auto" : "no-hide-descendants"}>
      <PressSpring
        reducedMotion={reducedMotion}
        accessibilityRole="button"
        accessibilityLabel={id === "tape" ? "Time and sales" : `${PANEL_LABEL[id]}, ${count ?? 0}${result === null ? "" : `, total ${money(result)}`}`}
        accessibilityHint="Opens the panel"
        onPress={() => onOpen(id)}
        style={({ pressed }) => [styles.card, { width: size, height: size }, pressed && { backgroundColor: UI.row }]}
      >
        <Animated.View pointerEvents="none" style={[styles.lit, lit]} />
        <Icon name={icon} color={tint} size={18} />
        {result !== null ? (
          <Text numberOfLines={1} adjustsFontSizeToFit minimumFontScale={0.6} style={[styles.value, styles.result, { color: tone(result) }]}>{money(result)}</Text>
        ) : (
          count !== null && <Animated.Text style={[styles.value, swell]}>{formatSize(count)}</Animated.Text>
        )}
      </PressSpring>
    </Animated.View>
  );
});

const styles = themed(() => StyleSheet.create({
  strip: { gap: 6 },
  cards: { flexGrow: 0 },
  row: { flexGrow: 1, justifyContent: "center" },
  slot: { overflow: "hidden", borderRadius: 16 },
  card: { borderRadius: 16, paddingHorizontal: 5, alignItems: "center", justifyContent: "center", gap: 2, backgroundColor: UI.panel, overflow: "hidden" },
  lit: { ...StyleSheet.absoluteFill, backgroundColor: withAlpha(UI.accent, 0.18) },
  value: { color: UI.text, fontFamily: fonts.semibold, fontSize: 17, lineHeight: 21, fontVariant: ["tabular-nums"] },
  result: { fontSize: 14 },
  dots: { height: 5, flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 5 },
  dot: { width: 5, height: 5, borderRadius: 2.5, backgroundColor: UI.raised },
  dotOn: { backgroundColor: UI.textDim },
  sheet: { flexGrow: 0, flexShrink: 1 },
  empty: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 13, paddingVertical: 16 },
}));
