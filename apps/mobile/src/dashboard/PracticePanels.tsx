import { themed, useThemeVersion } from "@stockwatcher/chart-native";
import { EMPTY_HOD, EMPTY_PENDING, glyphAria, infoGlyph, type HodChannel, type OpportunityAlert, type PendingChannel } from "@stockwatcher/shared";
import { useCallback, useSyncExternalStore } from "react";
import { Pressable, ScrollView, StyleSheet, Text } from "react-native";

import { Glyph } from "../glyphs/Glyph";
import { openOpportunity } from "../opportunity/OpportunitySheet";
import { showToast } from "../ui/toast";

import { usePracticeTrades } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { TradesCard } from "../practice/TradesCard";
import { colors, fonts } from "../theme";
import { DetectionPanel } from "./DetectionPanel";
import { FavoritesPanel } from "./FavoritesPanel";
import { HaltWatcher } from "./HaltWatcher";
import { HodPanel } from "./HodPanel";
import { MoversPanel } from "./MoversPanel";
import { OpportunitiesPanel } from "./OpportunitiesPanel";
import { PendingPanel } from "./PendingPanel";
import { RocketPanel } from "./RocketPanel";
import { RossPanel } from "./RossPanel";

/** The space between the cards (the dashboard's GAP: a closed card cancels its gap, motion/Collapse). */
const GAP = 8;

const NOOP = () => () => {};

/** A channel's state, re-read on its changes (the HOD scanner, the News pending card). */
function useChannel<S>(channel: { get(): S; subscribe(cb: () => void): () => void } | undefined, empty: S): S {
  const subscribe = useCallback((cb: () => void) => (channel ? channel.subscribe(cb) : NOOP()), [channel]);
  const get = useCallback(() => (channel ? channel.get() : empty), [channel, empty]);
  return useSyncExternalStore(subscribe, get, get);
}

/**
 * The dashboard's cards for the practice screen (the Chart tab; replay parity plan Phase 1, owner
 * 2026-11-23), in the dashboard's own order (DashboardScreen.tsx), every one on the REPLAY
 * connection the chart uses. A tapped row loads its ticker into the practice chart (`onPick`),
 * never the live dashboard. First the past practice trades, on one line until opened. Every other
 * card hides while it has 0 items. HOD Momentum runs on the replay
 * clock since 2026-12-26; News pending does not (the whole day's news is known at the start), which
 * an ⓘ says rather than an empty card (owner's Fold, 2026-12-20: the full sentence was a paragraph
 * on top of the cards; a tap reads it out now, the Bursts ⓘ's way).
 */
export function PracticePanels({ feed, token, onPick, reducedMotion, style }: { feed: MobileFeed; token: string | null; onPick: (symbol: string) => void; reducedMotion: boolean; style?: object }) {
  useThemeVersion();
  const hod = useChannel<ReturnType<HodChannel["get"]>>(feed.hod, EMPTY_HOD);
  const pending = useChannel<ReturnType<PendingChannel["get"]>>(feed.pending, EMPTY_PENDING);
  const past = usePracticeTrades(feed, token);
  const off = [hod.available && hod.connected && !hod.enabled ? "HOD Momentum" : null, pending.available && pending.snapshot && !pending.enabled ? "News pending" : null].filter((x): x is string => x !== null);
  const open = useCallback((symbol: string) => onPick(symbol), [onPick]);
  const plan = useCallback((a: OpportunityAlert) => openOpportunity(a, feed), [feed]);
  return (
    <ScrollView style={[{ flex: 1 }, style]} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} contentContainerStyle={{ paddingBottom: 8, gap: GAP }}>
      <TradesCard past={past} feed={feed} onPick={open} reducedMotion={reducedMotion} />
      {off.length > 0 && <LiveOnlyNote names={off} />}
      <HaltWatcher channel={feed.pressure} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <PendingPanel channel={feed.pending} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <OpportunitiesPanel channel={feed.opportunities} onPick={open} onPlan={plan} reducedMotion={reducedMotion} gap={GAP} />
      <RossPanel channel={feed.ross} detection={feed.detection} runners={feed.rocket} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <HodPanel channel={feed.hod} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <RocketPanel channel={feed.rocket} onPick={open} onPlan={plan} reducedMotion={reducedMotion} gap={GAP} />
      <FavoritesPanel channel={feed.favorites} runners={feed.rocket} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <DetectionPanel channel={feed.detection} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <MoversPanel kind="gainers" channel={feed.movers} runners={feed.rocket} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
      <MoversPanel kind="hot" channel={feed.movers} runners={feed.rocket} onPick={open} reducedMotion={reducedMotion} gap={GAP} />
    </ScrollView>
  );
}

/** "ⓘ Live only: …" on one quiet line; a tap reads the whole note out. */
function LiveOnlyNote({ names }: { names: readonly string[] }) {
  const g = infoGlyph(`${names.join(", ")} (live market only for now), and the research shadow alerts.`, "Not in practice yet");
  const text = glyphAria(g);
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={text} onPress={() => showToast(text, { ms: 6000, lines: 4 })} hitSlop={10} style={styles.note}>
      <Glyph g={g} />
      <Text numberOfLines={1} style={styles.noteText}>Live only: {names.join(", ")}</Text>
    </Pressable>
  );
}

const styles = themed(() => StyleSheet.create({
  note: { flexDirection: "row", alignItems: "center", gap: 6, minHeight: 24, paddingHorizontal: 2, alignSelf: "flex-start", maxWidth: "100%" },
  noteText: { flexShrink: 1, color: colors.textFaint, fontFamily: fonts.regular, fontSize: 11 },
}));
