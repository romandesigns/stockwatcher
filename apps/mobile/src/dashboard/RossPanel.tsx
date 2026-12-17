import { formatEtTime, withAlpha } from "@stockwatcher/chart-core";
import { themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { detectionFamilyLabel, detectionLinkGlyphs, detectionStage, detectionStageGlyphKind, detectionStateLabel, groupDetections, rossRowGlyphs, type RossGlyphs, rocketServerNow, ROSS_NEAR_PREVIEW, rossAttention, rossFreshness, rossItemCount, rossNearView, rossPanelMode, rossRowMarks, rossRowView, runnersBySymbol, type DetectionChannel, type DetectionEpisode, type RocketChannel, type RossChannel, type RossNearRowView, type RossRowView, type RossTone, type RowMarks, type TailMark } from "@stockwatcher/shared";
import { memo, useEffect, useState } from "react";
import { Animated, Linking, Pressable, StyleSheet, Text, View } from "react-native";

import { useDetection, useRocket, useRoss } from "../feed/hooks";
import { Flame, MarksLine, RowLine } from "./RowMarks";
import { Glyph } from "../glyphs/Glyph";
import { useRowPress } from "../glyphs/ValuesSheet";
import { Collapse } from "../motion/Collapse";
import { fonts } from "../theme";
import { useTickerPress } from "../ui/useTickerPress";
import { StarToggle } from "../ui/StarToggle";

const TONE: Record<RossTone, string> = themed(() => ({
  good: UI.good,
  critical: UI.critical,
  warning: UI.warning,
  accent: UI.accent,
  text: UI.text,
  muted: UI.textDim,
  dim: UI.textFaint,
}));

const hhmm = (ns: number) => formatEtTime(Math.round(ns / 1_000_000));

/**
 * The Ross Panel on the phone (owner, 2026-10-20; design canvas "Ross Panel", phone): its own
 * card under the Halt watcher row, the web side panel's rows stacked for the narrow screen. A
 * row earns a coloured edge only at the trigger or crossing it. The cues are the micro-pullback
 * stages the Detection Panel shows (one detector, 2026-10-21): stages, not entry signals.
 * Tapping a row opens its chart (the chart modal); press and hold opens its values sheet. Since
 * 2026-12-06 ("visual, not numeric"; shared rowGlyphs.ts rossRowGlyphs, the web's twin) the day
 * gain is the Δ bar, NEW a ring draining over its 5 minutes (so the accent stays for the crossing
 * edge), HALTED the pause glyph, the detection line a family + stage glyph. No rows, no
 * card (owner, 2026-10-22): it opens and closes by its real height (Collapse), `gap` being the
 * list's gap it sits in.
 */
export function RossPanel({ channel, detection, runners, onPick, reducedMotion, gap = 0 }: { channel: RossChannel; detection: DetectionChannel; runners: RocketChannel; onPick: (symbol: string, episodeId?: string, runEpoch?: string) => void; reducedMotion: boolean; gap?: number }) {
  useThemeVersion();
  const state = useRoss(channel);
  const detections = useDetection(detection);
  const detectionEpoch = detections.frame?.runEpoch;
  const bySymbol = new Map(groupDetections(detections.snapshot).map((g) => [g.symbol, g.selected]));
  const { enabled, panel } = state;
  // Today's Runners row per member: its path and the burst behind the flame (shared rowMarks.ts).
  const rocket = useRocket(runners);
  const byRunner = runnersBySymbol(rocket);
  // The server's market clock (clock.v1): its frames re-render this, so ages move without a timer.
  const nowMs = rocketServerNow(rocket) ?? 0;
  const rows =
    panel?.rows.map((w) => {
      const view = rossRowView(w, panel.cutoff, hhmm);
      const marks = rossRowMarks(w, byRunner.get(w.symbol), nowMs, formatEtTime);
      return { ...view, marks, trigger: w.setup?.trigger?.price ?? null, glyphs: rossRowGlyphs(w, view, marks, panel.cutoff) };
    }) ?? [];
  const attention = panel ? rossAttention(panel) : 0;
  // A dropped socket keeps the last rows and says so: they are the last known state, not now.
  const fresh = rossFreshness(state, hhmm);
  const near = rossNearView(state.readiness);
  const mode = rossPanelMode(panel);
  // No rows, no card (owner, 2026-10-22): off, not yet known and empty all hide it. It opens and
  // closes by its real height; a reconnect keeps the last rows, so it does not flash.
  return (
    <Collapse open={rossItemCount(state) > 0} reducedMotion={reducedMotion} gap={gap}>
    <View style={styles.card} accessibilityLabel="Ross Panel">
      <View style={styles.head}>
        <Text accessibilityRole="header" style={styles.title}>
          Ross Panel
        </Text>
        <Text style={styles.band}>$0.10–$25</Text>
        {/* The rule in force with "require a news catalyst" off: a neutral note (a setting, not an alarm). */}
        {mode.newsOptional && (
          <View style={styles.mode} accessibilityLabel={mode.title}>
            <Text style={styles.modeText}>{mode.label}</Text>
          </View>
        )}
        {attention > 0 && (
          <View style={styles.count} accessibilityLabel={`${attention} need attention`}>
            <Pulse color={UI.accent} size={6} reducedMotion={reducedMotion} />
            <Text style={styles.countText}>{attention}</Text>
          </View>
        )}
      </View>
      {fresh.stale && enabled === true && (
        <Text accessibilityRole="alert" style={[styles.stale, { color: TONE[fresh.tone] }]}>
          {fresh.label}
        </Text>
      )}
      <View style={[styles.rows, fresh.stale && styles.dimmed]}>
        {rows.map((r) => (
          <Row key={r.symbol} row={r} episode={bySymbol.get(r.symbol)} detectionCurrent={detections.connected && !detections.resyncing} onPick={(symbol) => onPick(symbol, bySymbol.get(symbol)?.episode_id, detectionEpoch)} reducedMotion={reducedMotion} />
        ))}
      </View>
      {near.rows.length > 0 && <NearSection rows={near.rows} total={near.total} onPick={(symbol) => onPick(symbol)} reducedMotion={reducedMotion} dimmed={fresh.stale} />}
    </View>
    </Collapse>
  );
}

/**
 * Near-qualifying (owner, 2026-11-22): price, gain and RVOL pass and only float or news is
 * UNKNOWN, so not on the panel. Under the members, quieter than them, each with a warning-toned
 * badge on a neutral surface ("Float ?" / "News ?"), never the accent. The first few show; the
 * rest open from a "more" row, closed by default, by their real height (Collapse).
 */
function NearSection({ rows, total, onPick, reducedMotion, dimmed }: { rows: RossNearRowView[]; total: number; onPick: (symbol: string) => void; reducedMotion: boolean; dimmed: boolean }) {
  useThemeVersion();
  const [open, setOpen] = useState(false);
  const head = rows.slice(0, ROSS_NEAR_PREVIEW);
  const rest = rows.slice(ROSS_NEAR_PREVIEW);
  const more = total - head.length;
  return (
    <View style={[styles.near, dimmed && styles.dimmed]} accessibilityLabel="Near-qualifying, evidence missing">
      <View style={styles.nearHead}>
        <Text accessibilityRole="header" style={styles.nearTitle}>
          Near · evidence missing
        </Text>
        <Text style={styles.nearCount}>{total}</Text>
      </View>
      {head.map((r) => <NearRow key={r.symbol} row={r} onPick={onPick} />)}
      {rest.length > 0 && (
        <>
          <Collapse open={open} reducedMotion={reducedMotion} gap={6}>
            <View style={styles.rows}>{rest.map((r) => <NearRow key={r.symbol} row={r} onPick={onPick} />)}</View>
          </Collapse>
          <Pressable accessibilityRole="button" accessibilityState={{ expanded: open }} accessibilityLabel={open ? "Show fewer near-qualifying stocks" : `Show ${more} more near-qualifying stocks`} onPress={() => setOpen((o) => !o)} style={({ pressed }) => [styles.more, pressed && { backgroundColor: UI.raised }]}>
            <Text style={styles.moreText}>{open ? "Fewer" : `${more} more`}</Text>
          </Pressable>
        </>
      )}
    </View>
  );
}

const NearRow = memo(function NearRow({ row: r, onPick }: { row: RossNearRowView; onPick: (symbol: string) => void }) {
  useThemeVersion();
  const press = useTickerPress(r.symbol, () => onPick(r.symbol));
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={r.aria} accessibilityHint="Opens its chart" {...press} style={({ pressed }) => [styles.nearRow, pressed && { backgroundColor: UI.raised }]}>
      <Text style={styles.nearSymbol}>{r.symbol}</Text>
      <Text style={styles.nearPrice}>{r.price}</Text>
      <Text style={[styles.small, { color: UI.good }]}>{r.gain}</Text>
      <Text style={styles.nearRvol}>{r.rvol}</Text>
      <View style={styles.nearBadges}>
        {r.badges.map((b) => (
          <View key={b.label} style={styles.nearBadge}>
            <Text style={styles.nearBadgeText}>{b.label}</Text>
          </View>
        ))}
      </View>
    </Pressable>
  );
});

/** Only a crossing in progress (accent) and a price at the trigger (amber) earn an edge: a broke-trigger is a past stage, never a green "go". */
const EDGE: Partial<Record<RossRowView["setup"]["state"], string>> = themed(() => ({ crossing: UI.accent, near: UI.warning }));

/**
 * One member as a lighter row (owner, 2026-10-26, design canvas "StockWatcher lighter rows";
 * phone artboard): ticker, price and day gain as text with the day line (the last minute its
 * thick tail, the trigger a dotted level), then the marks line. Press and hold reads every mark
 * out; the flame lights on a fresh Buying burst that holds its alert price. The cue edges stay.
 */
const Row = memo(function Row({ row: r, episode, detectionCurrent, onPick, reducedMotion }: { row: RossRowView & { marks: RowMarks; trigger: number | null; glyphs: RossGlyphs }; episode?: DetectionEpisode; detectionCurrent: boolean; onPick: (symbol: string) => void; reducedMotion: boolean }) {
  useThemeVersion();
  const [width, setWidth] = useState(0);
  const g = r.glyphs;
  const press = useRowPress(r.symbol, () => onPick(r.symbol), g.values);
  const detState = episode ? detectionStateLabel(episode.state) : "";
  const det = episode ? detectionLinkGlyphs(episode.family, detState, detectionStageGlyphKind(detectionStage(episode, detectionCurrent))) : null;
  const edge = EDGE[r.setup.state];
  const m = r.marks;
  // The filing or story behind the news pillar, and an offering's filing: links BESIDE the row
  // (their own 44 dp targets), not inside its press area.
  const links = [
    ...(r.news?.href ? [{ key: "news", href: r.news.href, text: `News: ${r.news.label} ↗`, label: `Open ${r.news.sec ? "the SEC filing" : "the story"} ${r.news.label}`, color: UI.textDim }] : []),
    ...r.flags.filter((f) => f.href).map((f) => ({ key: f.kind, href: f.href!, text: `${f.title} ↗`, label: `Open ${f.title}`, color: UI.warning })),
  ];
  return (
    <View>
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={r.aria}
      accessibilityHint="Opens its chart. Press and hold for its values"
      {...press}
      onLayout={(e) => setWidth(e.nativeEvent.layout.width)}
      style={({ pressed }) => [
        styles.row,
        m.flame?.lit && { backgroundColor: UI.raised },
        r.setup.state === "crossing" && { backgroundColor: withAlpha(UI.accent, 0.1) },
        r.dimmed && { opacity: 0.6 },
        pressed && { backgroundColor: UI.raised },
      ]}
    >
      {/* The cue's edge: a filled bar, not a border (house rule: no borders). */}
      {edge && <View style={[styles.edge, { backgroundColor: edge }]} />}
      <View style={styles.line}>
        <Flame flame={m.flame} />
        <Text style={styles.symbol}>{r.symbol}</Text>
        {(width === 0 || width >= PRICE_MIN_ROW) && <Text style={styles.price}>{r.price}</Text>}
        <Glyph g={g.change} />
        <Glyph g={g.isNew} testID="ross-new" />
        <Glyph g={g.halted} />
        <View style={styles.chartSlot}>
          <DayLine line={r.line} tail={m.tail} trigger={m.stage ? r.trigger : null} reducedMotion={reducedMotion} />
        </View>
        <StarToggle symbol={r.symbol} size={14} />
      </View>
      <MarksLine marks={m} />
      {r.flags.length > 0 && (
        // Warnings that ask for a check, on their own line: warning text on a raised neutral
        // surface, never the accent.
        <View style={styles.flagLine}>
          {r.flags.map((f) => (
            <View key={f.kind} style={styles.nearBadge}>
              <Text style={styles.nearBadgeText}>{f.label}</Text>
            </View>
          ))}
        </View>
      )}
      {episode && det && (
        // The detection as family + stage glyphs (its words are the line's accessible name).
        <View style={styles.detLine} accessible accessibilityLabel={`Detection: ${detectionFamilyLabel(episode.family)} · ${detState} · experimental${detectionCurrent ? "" : " · last received"}`}>
          <Glyph g={det.family} />
          <Glyph g={det.stage} />
          {!detectionCurrent && <Text style={styles.note}>last received</Text>}
        </View>
      )}
    </Pressable>
      {links.map((l) => (
        <Pressable key={l.key} accessibilityRole="link" accessibilityLabel={l.label} accessibilityHint="Opens in the browser" onPress={() => void Linking.openURL(l.href).catch(() => {})} style={({ pressed }) => [styles.link, pressed && { backgroundColor: UI.raised }]}>
          <Text style={[styles.linkText, { color: l.color }]} numberOfLines={1}>
            {l.text}
          </Text>
        </Pressable>
      ))}
    </View>
  );
});

/** Below this row width the price is dropped first (it stays in the values sheet). */
const PRICE_MIN_ROW = 280;

/** The row chart's box (dp): fits the Fold's ~360 dp cover screen beside the row's text. */
export const DAY_LINE_W = 72;
export const DAY_LINE_H = 28;

/**
 * The day's price line (owner, 2026-10-21: "a sense of how the actual price action ... is
 * developing before I actually click on the ticker"): every 30 s close from 04:00 ET and the
 * live price as its end (an older server: the last 15 s closes), good when it ends at or above
 * the day's first price, critical below, with a faint dotted previous-close baseline when it is
 * near the line (`rossLinePaths`, shared with the web row). Lighter rows (2026-10-26): the last
 * minute is its thick tail and a setup's trigger a dotted level (RowLine). It fades in when its
 * line first arrives; with reduced motion it simply appears. The box is reserved either way.
 */
export function DayLine({ line, tail = null, trigger = null, reducedMotion }: { line: RossRowView["line"]; tail?: TailMark | null; trigger?: number | null; reducedMotion: boolean }) {
  useThemeVersion();
  const has = line !== null;
  const [o] = useState(() => new Animated.Value(has ? (reducedMotion ? 1 : 0) : 0));
  useEffect(() => {
    if (!has) {
      o.setValue(0);
      return;
    }
    if (reducedMotion) {
      o.setValue(1);
      return;
    }
    const a = Animated.timing(o, { toValue: 1, duration: 240, useNativeDriver: true });
    a.start();
    return () => a.stop();
  }, [o, has, reducedMotion]);
  const color = line?.tone === "critical" ? UI.critical : UI.good;
  return (
    <Animated.View style={[styles.chart, { opacity: o }]} testID="ross-day-line">
      <RowLine line={line} tail={tail} trigger={trigger} width={DAY_LINE_W} height={DAY_LINE_H} color={color} />
    </Animated.View>
  );
}

/** A dot that breathes while something needs attention; still with reduced motion. */
function Pulse({ color, size, reducedMotion }: { color: string; size: number; reducedMotion: boolean }) {
  useThemeVersion();
  const [o] = useState(() => new Animated.Value(1));
  useEffect(() => {
    if (reducedMotion) {
      o.setValue(1);
      return;
    }
    const loop = Animated.loop(Animated.sequence([Animated.timing(o, { toValue: 0.35, duration: 500, useNativeDriver: true }), Animated.timing(o, { toValue: 1, duration: 500, useNativeDriver: true })]));
    loop.start();
    return () => loop.stop();
  }, [o, reducedMotion]);
  return <Animated.View style={{ width: size, height: size, borderRadius: size / 2, backgroundColor: color, opacity: o }} />;
}

const styles = themed(() => StyleSheet.create({
  card: { borderRadius: 14, backgroundColor: UI.panel, paddingVertical: 10, paddingHorizontal: 8, gap: 6 },
  head: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 4 },
  title: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  band: { color: UI.textFaint, fontSize: 11, fontVariant: ["tabular-nums"] },
  count: { marginLeft: "auto", flexDirection: "row", alignItems: "center", gap: 5, height: 22, paddingHorizontal: 8, borderRadius: 11, backgroundColor: withAlpha(UI.accent, 0.16) },
  countText: { color: UI.accentText, fontSize: 11 },
  stale: { fontSize: 11, paddingHorizontal: 4, paddingBottom: 2 },
  // The card's own row gap: the rows are separated by space, never borders.
  rows: { gap: 6 },
  dimmed: { opacity: 0.6 },
  row: { gap: 4, paddingVertical: 8, paddingHorizontal: 10, borderRadius: 10, backgroundColor: UI.row, overflow: "hidden" },
  edge: { position: "absolute", left: 0, top: 0, bottom: 0, width: 3 },
  top: { flexDirection: "row", alignItems: "center", gap: 8 },
  lines: { flex: 1, minWidth: 0, gap: 4 },
  chart: { width: DAY_LINE_W, height: DAY_LINE_H },
  // The day line takes the first line's free space's right end, before the star.
  chartSlot: { marginLeft: "auto" },
  line: { flexDirection: "row", alignItems: "center", gap: 7 },
  symbol: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  price: { color: UI.textDim, fontSize: 12.5, fontVariant: ["tabular-nums"] },
  small: { fontSize: 12, fontVariant: ["tabular-nums"] },
  m1: { marginLeft: "auto", fontSize: 12, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  badge: { borderRadius: 4, paddingHorizontal: 5, paddingVertical: 1 },
  badgeText: { color: UI.accentFg, fontSize: 9, fontFamily: fonts.semibold },
  setup: { flexShrink: 1, fontSize: 11 },
  note: { color: UI.textDim, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  detLine: { flexDirection: "row", alignItems: "center", gap: 6 },
  tag: { marginLeft: "auto", fontSize: 11 },
  near: { gap: 6, paddingTop: 8 },
  nearHead: { flexDirection: "row", alignItems: "baseline", gap: 6, paddingHorizontal: 4 },
  nearTitle: { color: UI.textDim, fontSize: 11, fontFamily: fonts.semibold },
  nearCount: { color: UI.textFaint, fontSize: 11, fontVariant: ["tabular-nums"] },
  // 44 dp touch target; quieter than a member row (no fill of its own beyond the row tone).
  nearRow: { minHeight: 44, flexDirection: "row", flexWrap: "wrap", alignItems: "center", columnGap: 8, rowGap: 4, paddingVertical: 6, paddingHorizontal: 10, borderRadius: 10, backgroundColor: UI.row },
  nearSymbol: { color: UI.textDim, fontSize: 13, fontFamily: fonts.semibold },
  nearPrice: { color: UI.textDim, fontSize: 12, fontVariant: ["tabular-nums"] },
  nearRvol: { color: UI.textFaint, fontSize: 11, fontVariant: ["tabular-nums"] },
  nearBadges: { marginLeft: "auto", flexDirection: "row", gap: 4 },
  // Warning text on a raised neutral surface: a missing-evidence state, never the accent.
  nearBadge: { borderRadius: 4, paddingHorizontal: 6, paddingVertical: 1, backgroundColor: UI.raised },
  nearBadgeText: { color: UI.warning, fontSize: 10, fontFamily: fonts.semibold },
  mode: { borderRadius: 4, paddingHorizontal: 6, paddingVertical: 1, backgroundColor: UI.row },
  modeText: { color: UI.textDim, fontSize: 10, fontFamily: fonts.semibold },
  flagLine: { flexDirection: "row", flexWrap: "wrap", gap: 4 },
  link: { minHeight: 44, justifyContent: "center", paddingHorizontal: 10, borderRadius: 10 },
  linkText: { fontSize: 11, fontFamily: fonts.regular },
  more: { minHeight: 44, justifyContent: "center", paddingHorizontal: 10, borderRadius: 10 },
  moreText: { color: UI.textDim, fontSize: 12 },
}));
