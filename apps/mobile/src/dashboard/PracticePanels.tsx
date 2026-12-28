import { themed, useThemeVersion } from "@stockwatcher/chart-native";
import { detectionViewCounts, EMPTY_HOD, EMPTY_PENDING, glyphAria, hodItemCount, infoGlyph, moversCount, opportunityItemCount, pendingItemCount, rocketItemCount, rossItemCount, type HodChannel, type OpportunityAlert, type PendingChannel } from "@stockwatcher/shared";
import type { PaperTrades } from "@stockwatcher/chart-core";
import { Fragment, useCallback, useMemo, useSyncExternalStore } from "react";
import { Pressable, ScrollView, StyleSheet, Text } from "react-native";

import { Glyph } from "../glyphs/Glyph";
import { openOpportunity } from "../opportunity/OpportunitySheet";
import { showToast } from "../ui/toast";

import { useDetection, useMovers, usePracticeTrades, usePressureBoard, useRocket, useRoss } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { TradesCard } from "../practice/TradesCard";
import { useApp } from "../state/store";
import { colors, fonts } from "../theme";
import { DetectionPanel } from "./DetectionPanel";
import { FavoritesPanel } from "./FavoritesPanel";
import { HaltWatcher } from "./HaltWatcher";
import { HodPanel } from "./HodPanel";
import { MoversPanel } from "./MoversPanel";
import { OpportunitiesPanel } from "./OpportunitiesPanel";
import type { StripPanel } from "./panelStripModel";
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
 * The dashboard's cards beside the practice charts, on a wide screen; a phone has a card per panel
 * instead (PanelStrip) (the Chart tab; replay parity plan Phase 1, owner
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
  return (
    <ScrollView style={[{ flex: 1 }, style]} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} contentContainerStyle={{ paddingBottom: 8, gap: GAP }}>
      {COLUMN_ORDER.map((id) => (
        <Fragment key={id}>
          <PracticePanel id={id} feed={feed} past={past} onPick={onPick} reducedMotion={reducedMotion} />
          {id === "trades" && off.length > 0 && <LiveOnlyNote names={off} />}
        </Fragment>
      ))}
    </ScrollView>
  );
}

/** The dashboard's own order (DashboardScreen.tsx), the past trades first. */
const COLUMN_ORDER: readonly StripPanel[] = ["trades", "halt", "pending", "opportunities", "ross", "hod", "rocket", "favorites", "signals", "gainers", "hot"];

/**
 * One practice panel, on the REPLAY connection: in the column beside the charts, or `alone` in a
 * phone's bottom sheet (PanelStrip), where Trades opens with its list.
 */
export function PracticePanel({ id, feed, past, onPick, reducedMotion, alone = false }: { id: StripPanel; feed: MobileFeed; past: PaperTrades | null; onPick: (symbol: string) => void; reducedMotion: boolean; alone?: boolean }) {
  const pick = useCallback((symbol: string) => onPick(symbol), [onPick]);
  const plan = useCallback((a: OpportunityAlert) => openOpportunity(a, feed), [feed]);
  const common = { onPick: pick, reducedMotion, gap: alone ? 0 : GAP };
  switch (id) {
    case "trades":
      return <TradesCard past={past} feed={feed} onPick={pick} reducedMotion={reducedMotion} startListed={alone} />;
    case "halt":
      return <HaltWatcher channel={feed.pressure} {...common} />;
    case "pending":
      return <PendingPanel channel={feed.pending} {...common} />;
    case "opportunities":
      return <OpportunitiesPanel channel={feed.opportunities} onPlan={plan} {...common} />;
    case "ross":
      return <RossPanel channel={feed.ross} detection={feed.detection} runners={feed.rocket} {...common} />;
    case "hod":
      return <HodPanel channel={feed.hod} {...common} />;
    case "rocket":
      return <RocketPanel channel={feed.rocket} onPlan={plan} {...common} />;
    case "favorites":
      return <FavoritesPanel channel={feed.favorites} runners={feed.rocket} {...common} />;
    case "signals":
      return <DetectionPanel channel={feed.detection} {...common} />;
    case "gainers":
      return <MoversPanel kind="gainers" channel={feed.movers} runners={feed.rocket} {...common} />;
    case "hot":
      return <MoversPanel kind="hot" channel={feed.movers} runners={feed.rocket} {...common} />;
  }
}

/** How many items each panel holds now: the panels' own hide-when-empty counts (shared panels.ts). */
export function usePracticeCounts(feed: MobileFeed): Record<Exclude<StripPanel, "trades">, number> {
  const rocket = useRocket(feed.rocket);
  const detection = useDetection(feed.detection);
  const ross = useRoss(feed.ross);
  const movers = useMovers(feed.movers);
  const hod = useChannel<ReturnType<HodChannel["get"]>>(feed.hod, EMPTY_HOD);
  const pending = useChannel<ReturnType<PendingChannel["get"]>>(feed.pending, EMPTY_PENDING);
  const opportunities = useChannel(feed.opportunities, feed.opportunities.get());
  const halt = usePressureBoard(feed.pressure).length;
  const favorites = useApp((s) => s.favorites.length);
  // Grouping the episodes is the one count that costs something: only when their frame changes.
  const signals = useMemo(() => {
    const c = detectionViewCounts(detection);
    // The active ones; with none, the recent ones the panel then lists.
    return c.active || c.recent;
  }, [detection]);
  return {
    rocket: rocketItemCount(rocket),
    signals,
    ross: rossItemCount(ross),
    gainers: moversCount(movers, "gainers"),
    hot: moversCount(movers, "hot"),
    hod: hodItemCount(hod),
    pending: pendingItemCount(pending),
    opportunities: opportunityItemCount(opportunities),
    halt,
    favorites,
  };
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
