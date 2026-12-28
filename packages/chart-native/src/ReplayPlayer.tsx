import { liveTheme, themed, useThemeVersion } from "./liveTheme.ts";
import {
  alertDots,
  alertJumpScope,
  alertLabel,
  alertNear,
  alertsForSymbol,
  formatDayKey,
  formatEtTime,
  nextAlert,
  prevAlert,
  REPLAY_ALERT_COLOR,
  REPLAY_SPEEDS,
  replayBarLayout,
  replaySpeedLabel,
  SCRUBBER_BARS,
  SCRUBBER_TICK_HOURS,
  scrubberBars,
  scrubberFraction,
  scrubberKeySeek,
  scrubberSegments,
  scrubberSpan,
  scrubberTicks,
  scrubberTimeAt,
  scrubberTooltip,
  scrubberVolumeAt,
  sessionOf,
  sessionProgress,
  type AlertDot,
  type Candle,
  type Clock,
  type ReplayAlert,
  type ScrubberBar,
  type ScrubberSegment,
  type ScrubberSpan,
  type ScrubberTick,
  type SessionBand,
} from "@stockwatcher/chart-core";
import { useEffect, useMemo, useState } from "react";
import { Platform, Pressable, ScrollView, StyleSheet, Text, View, type GestureResponderEvent, type LayoutChangeEvent, type StyleProp, type ViewStyle } from "react-native";
import Animated, { Easing, FadeIn, useAnimatedStyle, useSharedValue, withTiming } from "react-native-reanimated";
import { Sheet } from "./sheets.tsx";
import { Icon, playHaptic, UI } from "./ui.tsx";

// The phone's replay controls: chart-web's ReplayPlayer for React Native, the same workflow (owner,
// 2026-12-28: "reproduce the same workflow for the replay playback implemented on the web/desktop"),
// from the same chart-core maths (replayBar.ts). One slim row holds one of two things:
//
// - stopped: a quiet button with the day and the time, that opens the setup sheet;
// - running (playing or paused): play/pause (the accent), stop, and the day, the clock and the
//   day's progress, which is one button that opens the same sheet.
//
// The sheet holds everything else: day (with "This stock / Whole market"), ticker, the full
// timeline, the jumps, the speeds, and Start while stopped. Until then the phone had a two-row bar
// (scrubber strip, play, alert jumps, speed, more) that took the chart's height. The row sits under
// the chart, in reach of the thumb, where the web has it in the header. Every target is at least
// 44 dp; the timeline's tooltip shows while dragging (touch has no hover).

// The app embeds Geist (apps/mobile theme.ts `fonts`, the expo-font plugin's names); no mono face
// is embedded, so the clock uses the platform's monospace with tabular figures.
const MONO = Platform.select({ ios: "Menlo", default: "monospace" });
const SANS = Platform.select({ ios: "Geist-Regular", default: "Geist_400Regular" });
const SANS_SEMI = Platform.select({ ios: "Geist-SemiBold", default: "Geist_600SemiBold" });
const SESSION_NAME = { overnight: "overnight", pre: "pre-market", regular: "regular session", after: "after hours" } as const;
/** Shared with the web's ReplayScrubber: a seek's target stays drawn until the rebuilt clock reaches it. */
const HOLD_MS = 180_000;
/**
 * The replay's own colours (its surface steps between the palette's, and the three market sessions,
 * the web's index.css --session-*), per theme: read during render, so they follow a theme change.
 */
const RB = themed(() =>
  liveTheme().dark
    ? { secondaryText: "#c3c9d1", bar: "rgba(238, 241, 245, 0.2)", tick: "#8a929c", control: "#1e252e", tip: "#232b35", chosen: "#333e4b", band: { pre: "#173746", regular: "#1f4033", after: "#3a2a52" }, line: { pre: "#3f8199", regular: "#4a9474", after: "#8460b5" } }
    : { secondaryText: "#3a434d", bar: "rgba(23, 28, 34, 0.2)", tick: "#6b7480", control: "#dfe4ea", tip: "#ffffff", chosen: "#ffffff", band: { pre: "#c5e0ec", regular: "#c9e6d8", after: "#ddd0f0" }, line: { pre: "#3a86a3", regular: "#3b8f6b", after: "#8059b8" } },
);

export interface ReplayPlayerProps {
  clock: Clock | null;
  /** The play state a press asked for, shown until the server's clock agrees (chart-core shownPlay). */
  play: { playing: boolean; pending: boolean };
  onPlayPause: () => void;
  onSpeedChange: (speed: number) => void;
  /** Jump the replay; the server rebuilds and resends. */
  onSeek: (t: number) => void;
  bands: readonly SessionBand[];
  candles: readonly Pick<Candle, "t" | "v">[];
  symbol: string;
  /** Formatted last price, "" when unknown. */
  price: string;
  /** Opens the ticker search sheet; its pick replaces the chart. */
  onTickerPress: () => void;
  /** The replay day, "YYYY-MM-DD", or null when there is none yet, and its long label. */
  day: string | null;
  dayLabel: string | null;
  /** A picked day still loading ("Oct 22"), shown as "Loading Oct 22…". */
  loadingDay?: string | null;
  /** Opens the day sheet; absent = the date is plain text (nothing to pick). */
  onDayPress?: () => void;
  /** Every Runners entry of the replay day, all tickers. */
  alerts?: readonly ReplayAlert[];
  /** An "any ticker" alert jump also opens that ticker (chart-core alertJumpScope). */
  onOpenTicker?: (symbol: string) => void;
  /** Practice is stopped: the row is the button that opens the sheet, and the sheet ends in Start. */
  stopped: boolean;
  /** Stop: pauses the replay where it is. The place in the day and the account stay. */
  onStop: () => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The row's width in dp; the sheet's labels and ticks follow it (< 600 the cover screen's). */
  width: number;
  reducedMotion?: boolean;
  style?: StyleProp<ViewStyle>;
}

/**
 * The sheet's timeline: the day's three sessions in their colours, the volume histogram (the played
 * part in the accent), the hour ticks, the playhead and the alert dots, each a target of its own.
 */
function Scrubber({
  span,
  segments,
  bars,
  ticks,
  dots,
  now,
  onSeek,
  disabled,
  short,
  reducedMotion,
  height,
}: {
  span: ScrubberSpan;
  segments: readonly ScrubberSegment[];
  bars: readonly ScrubberBar[];
  ticks: readonly ScrubberTick[];
  dots: readonly AlertDot[];
  now: number | null;
  onSeek: (t: number) => void;
  disabled: boolean;
  short: boolean;
  reducedMotion?: boolean;
  height: number;
}) {
  useThemeVersion();
  const [width, setWidth] = useState(0);
  const [drag, setDrag] = useState<{ t: number; x: number } | null>(null);
  const [held, setHeld] = useState<{ t: number; from: number | null } | null>(null);
  if (held && now !== null && now !== held.from && Math.abs(now - held.t) < Math.max(5_000, Math.abs((held.from ?? now) - held.t) / 2)) setHeld(null);
  useEffect(() => {
    if (!held) return;
    const id = setTimeout(() => setHeld(null), HOLD_MS);
    return () => clearTimeout(id);
  }, [held]);

  const seek = (t: number) => {
    setHeld({ t, from: now });
    playHaptic("selection");
    onSeek(t);
  };
  const shown = drag?.t ?? held?.t ?? now;
  const frac = shown === null ? null : scrubberFraction(span, shown);

  // The playhead glides between clock ticks (a timing, not a spring: it is a clock), and follows
  // a finger exactly. Reduced motion: it jumps.
  const pos = useSharedValue(frac ?? 0);
  useEffect(() => {
    if (frac === null) return;
    pos.value = drag || reducedMotion ? frac : withTiming(frac, { duration: 200, easing: Easing.linear });
  }, [frac, drag, reducedMotion, pos]);
  // In percent: a reopened sheet lays out after this first runs, and a paused clock never moves it again.
  const headStyle = useAnimatedStyle(() => ({ left: `${pos.value * 100}%` }));

  const at = (e: GestureResponderEvent) => {
    const x = Math.min(width, Math.max(0, e.nativeEvent.locationX));
    return { x, t: scrubberTimeAt(span, width, x) };
  };
  const tipAlert = drag ? alertNear(dots, width, drag.x, 10)?.alert : undefined;
  const tip = drag ? scrubberTooltip(drag.t, scrubberVolumeAt(bars, span, drag.t), tipAlert ?? null) : null;
  const valueText = shown === null ? "Clock not started" : `${formatEtTime(shown, true)} Eastern, ${SESSION_NAME[sessionOf(shown)]}`;
  const step = (key: string) => {
    if (disabled) return;
    const t = scrubberKeySeek(key, false, shown ?? span.start, span);
    if (t !== null) seek(t);
  };

  // The track takes the touches (its children ignore them, so locationX is the track's).
  const track = {
    accessible: true,
    accessibilityRole: "adjustable",
    accessibilityLabel: "Replay position",
    accessibilityHint: "Drag to scrub, release to jump the replay there",
    accessibilityValue: { text: valueText },
    accessibilityState: { disabled },
    accessibilityActions: [{ name: "increment" }, { name: "decrement" }],
    onAccessibilityAction: (e: { nativeEvent: { actionName: string } }) => step(e.nativeEvent.actionName === "increment" ? "ArrowRight" : "ArrowLeft"),
    onStartShouldSetResponder: () => !disabled && width > 0,
    onMoveShouldSetResponder: () => !disabled && width > 0,
    onResponderTerminationRequest: () => false,
    onResponderGrant: (e: GestureResponderEvent) => setDrag(at(e)),
    onResponderMove: (e: GestureResponderEvent) => setDrag(at(e)),
    // One seek per release: each one rebuilds the replay on the server.
    onResponderRelease: () => {
      if (drag) seek(drag.t);
      setDrag(null);
    },
    onResponderTerminate: () => setDrag(null),
  } as const;
  const tipBox = tip && drag && (
    <View pointerEvents="none" style={[s.tip, { top: 26 }, { left: Math.max(0, Math.min(width - 190, drag.x - 60)) }]} accessibilityLiveRegion="polite">
      <Text style={[s.tipText, { fontFamily: MONO }]}>{tip.time}</Text>
      {tip.volume && <Text style={[s.tipText, { color: UI.textDim }]}>{tip.volume}</Text>}
      {tip.alert && tipAlert && <Text style={[s.tipText, { color: REPLAY_ALERT_COLOR[tipAlert.kind] }]}>{tip.alert}</Text>}
    </View>
  );

  return (
    <View style={[s.scrubber, { height }]} onLayout={(e: LayoutChangeEvent) => setWidth(e.nativeEvent.layout.width)}>
      <View style={StyleSheet.absoluteFill} {...track}>
        <View pointerEvents="none" style={s.bands}>
          {segments.map((seg) => (
            <View key={seg.kind} style={[s.band, { width: `${(seg.to - seg.from) * 100}%`, backgroundColor: RB.band[seg.kind] }]}>
              <Text numberOfLines={1} style={s.bandLabel}>
                {short ? seg.short : seg.label}
              </Text>
            </View>
          ))}
        </View>
        <View pointerEvents="none" style={s.bars}>
          {bars.map((b) => (
            <View key={b.t} style={[s.bar, { height: `${Math.round(b.h * 100)}%`, backgroundColor: shown !== null && b.t < shown ? UI.accent : RB.bar }]} />
          ))}
        </View>
        <View pointerEvents="none" style={s.ticks}>
          {ticks.map((t) => (
            <Text key={t.t} style={[s.tick, { left: t.frac * width, transform: [{ translateX: -t.frac * 34 }] }]}>
              {t.label}
            </Text>
          ))}
        </View>
      </View>
      {/* Alert dots: each a 44 dp target that jumps to its alert. */}
      {dots.map((d) => (
        <Pressable
          key={`${d.alert.symbol}-${d.alert.kind}-${d.alert.t}`}
          accessibilityRole="button"
          accessibilityLabel={`${d.label}, jump there`}
          disabled={disabled}
          onPress={() => seek(d.alert.t)}
          hitSlop={12}
          style={[s.dotHit, { left: d.frac * width - 10 }]}
        >
          <View style={[s.dot, { backgroundColor: REPLAY_ALERT_COLOR[d.alert.kind] }]} />
        </Pressable>
      ))}
      {frac !== null && (
        <Animated.View pointerEvents="none" style={[s.head, headStyle]}>
          <View style={s.headLine} />
          <View style={s.handle} />
        </Animated.View>
      )}
      {tipBox}
    </View>
  );
}

/** The player's progress: the day as a thin line in its three session colours, the played part in the accent, the alerts above. */
function ProgressLine({ segments, dots, frac }: { segments: readonly ScrubberSegment[]; dots: readonly AlertDot[]; frac: number | null }) {
  useThemeVersion();
  const pct = (f: number) => `${f * 100}%` as const;
  return (
    <View style={s.progressLine} pointerEvents="none" importantForAccessibility="no-hide-descendants" accessibilityElementsHidden>
      <View style={s.lineTrack}>
        {segments.map((seg) => (
          <View key={seg.kind} style={{ flex: seg.to - seg.from, backgroundColor: RB.line[seg.kind] }} />
        ))}
      </View>
      {frac !== null && <View style={[s.linePlayed, { width: pct(frac) }]} />}
      {dots.map((d) => (
        <View key={`${d.alert.symbol}-${d.alert.kind}-${d.alert.t}`} style={[s.lineDot, { left: pct(d.frac), backgroundColor: REPLAY_ALERT_COLOR[d.alert.kind] }]} />
      ))}
      {frac !== null && <View style={[s.lineHead, { left: pct(frac) }]} />}
    </View>
  );
}

/** A jump of the sheet. `dot`: the session it lands in, or an alert's colour. */
function Chip({ label, a11y, dot, disabled, onPress, inline }: { label: string; a11y: string; dot: string; disabled: boolean; onPress: () => void; inline: boolean }) {
  useThemeVersion();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={a11y}
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [s.chip, inline && s.chipInline, pressed && { backgroundColor: UI.raised }, disabled && s.disabled]}
    >
      <View style={[s.chipDot, { backgroundColor: dot }]} />
      <Text style={s.chipText} numberOfLines={1}>{label}</Text>
    </Pressable>
  );
}

/** The phone's replay controls. See the file comment; the web twin is chart-web ReplayPlayer. */
export function ReplayPlayer(p: ReplayPlayerProps) {
  useThemeVersion();
  const { clock, bands, candles, symbol, alerts = NO_ALERTS, stopped, open, onOpenChange } = p;
  const layout = replayBarLayout(p.width) === "cover" ? "cover" : "fold";
  const cover = layout === "cover";
  const controllable = !!clock && clock.mode !== "live";
  const playing = p.play.playing;
  const span = useMemo(() => scrubberSpan(bands), [bands]);
  const segments = useMemo(() => scrubberSegments(bands), [bands]);
  const dots = useMemo(() => (span ? alertDots(alertsForSymbol(alerts, symbol), span) : []), [alerts, symbol, span]);
  const time = clock ? formatEtTime(clock.now, true) : "--:--:--";
  const entering = p.reducedMotion ? undefined : FadeIn.duration(180);

  return (
    <>
      {stopped ? (
        <Animated.View key="stopped" entering={entering} style={p.style}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Replay stopped${p.dayLabel ? `, ${p.dayLabel}` : ""}, ${time} Eastern. Set up practice`}
            onPress={() => onOpenChange(true)}
            style={({ pressed }) => [s.row, s.setup, pressed && { backgroundColor: UI.row }]}
          >
            <Icon name="replay" color={UI.textDim} size={16} />
            {p.loadingDay ? (
              <Text style={s.setupText}>Loading {p.loadingDay}…</Text>
            ) : (
              <>
                <Text style={s.setupText}>{p.dayLabel ?? "Set up practice"}</Text>
                {clock && <Text style={s.setupTime}>{formatEtTime(clock.now)}</Text>}
              </>
            )}
          </Pressable>
        </Animated.View>
      ) : (
        <Animated.View key="player" entering={entering} style={[s.row, s.player, p.style]}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={playing ? "Pause replay" : "Play replay"}
            accessibilityState={{ disabled: !controllable, busy: p.play.pending }}
            disabled={!controllable}
            onPress={p.onPlayPause}
            style={({ pressed }) => [s.round, { backgroundColor: UI.accent }, pressed && { opacity: 0.8 }, !controllable && s.disabled]}
          >
            <Icon name={playing ? "pause" : "play"} color={UI.accentFg} size={18} />
          </Pressable>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Stop practice"
            accessibilityState={{ disabled: !controllable }}
            disabled={!controllable}
            onPress={p.onStop}
            style={({ pressed }) => [s.round, pressed && { backgroundColor: UI.row }, !controllable && s.disabled]}
          >
            <Icon name="stop" color={UI.textDim} size={18} />
          </Pressable>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Replay controls: ${p.dayLabel ?? "no day"}, ${time} Eastern`}
            accessibilityState={{ expanded: open }}
            onPress={() => onOpenChange(true)}
            style={({ pressed }) => [s.info, pressed && { backgroundColor: UI.row }]}
          >
            <Text style={s.infoDay} numberOfLines={1}>{p.loadingDay ? `Loading ${p.loadingDay}…` : p.day ? formatDayKey(p.day) : "—"}</Text>
            <Text style={s.infoTime} numberOfLines={1}>{time}</Text>
            <ProgressLine segments={segments} dots={dots} frac={span && clock ? scrubberFraction(span, clock.now) : null} />
          </Pressable>
        </Animated.View>
      )}
      <Sheet open={open} onClose={() => onOpenChange(false)} title={stopped ? "Set up practice" : "Replay"} reducedMotion={p.reducedMotion}>
        {/* Scrolls only where it does not fit (a phone on its side). */}
        <ScrollView style={s.sheetScroll} contentContainerStyle={[s.sheetBody, cover && s.sheetBodyCover]} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} alwaysBounceVertical={false}>
          <Controls {...p} alerts={alerts} candles={candles} span={span} segments={segments} dots={dots} controllable={controllable} time={time} cover={cover} />
        </ScrollView>
        {/* Under the scroll, not in it: always in reach, however short the screen. */}
        {stopped && (
          // A day still loading has nothing to play yet: the server says when it is there.
          <Pressable
            accessibilityRole="button"
            accessibilityState={{ disabled: !controllable || !!p.loadingDay }}
            disabled={!controllable || !!p.loadingDay}
            onPress={() => {
              p.onPlayPause();
              onOpenChange(false);
            }}
            style={({ pressed }) => [s.start, pressed && { opacity: 0.8 }, (!controllable || !!p.loadingDay) && s.disabled]}
          >
            <Icon name="play" color={UI.accentFg} size={18} />
            <Text style={s.startText}>{p.loadingDay ? `Loading ${p.loadingDay}…` : `Start at ${clock ? formatEtTime(clock.now) : "--:--"}`}</Text>
          </Pressable>
        )}
      </Sheet>
    </>
  );
}
const NO_ALERTS: readonly ReplayAlert[] = [];

/** What the sheet holds, in the web dialog's order. Mounted (and computed) only while it is open. */
function Controls(p: ReplayPlayerProps & { alerts: readonly ReplayAlert[]; span: ScrubberSpan | null; segments: readonly ScrubberSegment[]; dots: readonly AlertDot[]; controllable: boolean; time: string; cover: boolean }) {
  useThemeVersion();
  const { clock, bands, candles, symbol, alerts, span, segments, dots, controllable, time, cover, stopped } = p;
  const layout = cover ? "cover" : "fold";
  // Bands and histogram, then the hour ticks.
  const timelineH = cover ? 96 : 112;
  const playing = p.play.playing;
  const bars = useMemo(() => (span ? scrubberBars(candles, span, SCRUBBER_BARS[layout]) : []), [candles, span, layout]);
  const ticks = useMemo(() => (span ? scrubberTicks(span, SCRUBBER_TICK_HOURS[layout]) : []), [span, layout]);
  const scope = useMemo(() => alertJumpScope(alerts, symbol), [alerts, symbol]);
  const now = clock?.now ?? null;
  const prev = now === null ? null : prevAlert(scope.alerts, now);
  const next = now === null ? null : nextAlert(scope.alerts, now);
  // No alerts on this ticker today: the jumps cover every ticker, and open the one they land on.
  const any = scope.any ? " · any" : "";
  const progress = clock && bands.length ? sessionProgress(clock.now, bands).text : "";
  const jumps = [
    { key: "start", label: "04:00", a11y: "Jump to 04:00, the pre-market open", dot: RB.line.pre, target: span?.start ?? null, sym: undefined },
    { key: "open", label: "09:30 open", a11y: "Jump to 09:30, the regular open", dot: RB.line.regular, target: bands.find((b) => b.kind === "regular")?.start ?? null, sym: undefined },
    { key: "prev", label: `Previous alert${any}`, a11y: prev ? `Previous alert: ${alertLabel(prev, true)}` : "No earlier alert", dot: REPLAY_ALERT_COLOR.fast, target: prev?.t ?? null, sym: scope.any ? prev?.symbol : undefined },
    { key: "next", label: `Next alert${any}`, a11y: next ? `Next alert: ${alertLabel(next, true)}` : "No later alert", dot: REPLAY_ALERT_COLOR.fast, target: next?.t ?? null, sym: scope.any ? next?.symbol : undefined },
  ];
  const speed = clock?.speed ?? 1;
  // The day and the ticker: a row of their own on the cover screen, beside the clock where there is room.
  const fields = (
    <View style={[s.fields, !cover && s.fieldsBeside]}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={p.loadingDay ? `Replay day ${p.dayLabel ?? ""}, loading ${p.loadingDay}` : p.onDayPress ? `Replay day ${p.dayLabel ?? ""}${clock?.scope === "chart" ? ", this stock only" : ""}, change` : `Replay date ${p.dayLabel ?? "unknown"}`}
        disabled={!p.onDayPress}
        onPress={p.onDayPress}
        style={({ pressed }) => [s.control, s.dayControl, pressed && { backgroundColor: UI.raised }]}
      >
        <Icon name="calendar" color={UI.text} size={16} />
        <Text style={[s.controlText, s.grow, !p.onDayPress && { color: UI.textDim }]} numberOfLines={1}>{p.loadingDay ? `Loading ${p.loadingDay}…` : (p.dayLabel ?? "—")}</Text>
        {clock?.scope === "chart" && !cover && !p.loadingDay && <Text style={s.note} numberOfLines={1}>1 stock</Text>}
        {p.onDayPress && <Icon name="chevronDown" color={UI.textDim} size={12} />}
      </Pressable>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${symbol || "No ticker"}${p.price ? `, ${p.price}` : ""}: search tickers`}
        onPress={p.onTickerPress}
        style={({ pressed }) => [s.control, s.grow, pressed && { backgroundColor: UI.raised }]}
      >
        <Icon name="search" color={UI.text} size={16} />
        <Text style={[s.controlText, { fontFamily: SANS_SEMI, flexShrink: 0 }]} numberOfLines={1}>{symbol || "—"}</Text>
        {!!p.price && <Text style={[s.controlText, { color: UI.textDim }]} numberOfLines={1}>${p.price}</Text>}
      </Pressable>
    </View>
  );
  return (
    <>
      <View style={s.sheetRow}>
        {!stopped && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={playing ? "Pause replay" : "Play replay"}
            accessibilityState={{ disabled: !controllable, busy: p.play.pending }}
            disabled={!controllable}
            onPress={p.onPlayPause}
            style={({ pressed }) => [s.play, pressed && { opacity: 0.8 }, !controllable && s.disabled]}
          >
            <Icon name={playing ? "pause" : "play"} color={UI.accentFg} size={20} />
          </Pressable>
        )}
        <View style={s.grow} accessible accessibilityLabel={clock ? `${time} Eastern, ${progress}` : "Clock not started"}>
          <Text style={s.time}>{time}</Text>
          <Text style={s.progress} numberOfLines={1}>{progress}</Text>
        </View>
        {!cover && fields}
      </View>
      {cover && fields}
      {/* The handle stands 10 dp above the bands: the body's gap leaves it that room. */}
      {span ? (
        <Scrubber span={span} segments={segments} bars={bars} ticks={ticks} dots={dots} now={now} onSeek={p.onSeek} disabled={!controllable} short={cover} reducedMotion={p.reducedMotion} height={timelineH} />
      ) : (
        <View style={[s.empty, { height: timelineH }]}>
          <Text style={s.progress}>{clock ? "No session for this day" : "Waiting for the replay clock…"}</Text>
        </View>
      )}
      <View style={s.group}>
        <Text style={s.label}>Jump to</Text>
        <View style={s.wrap}>
          {jumps.map((j) => (
            <Chip
              key={j.key}
              label={j.label}
              a11y={j.a11y}
              dot={j.dot}
              inline={!cover}
              disabled={!controllable || j.target === null}
              onPress={() => {
                if (j.target === null) return;
                if (j.sym) p.onOpenTicker?.(j.sym);
                p.onSeek(j.target);
              }}
            />
          ))}
        </View>
      </View>
      <View style={s.group}>
        <Text style={s.label}>Speed</Text>
        <View style={s.speeds} accessibilityRole="radiogroup" accessibilityLabel="Replay speed">
          {REPLAY_SPEEDS.map((v) => {
            const on = v === speed;
            return (
              <Pressable
                key={v}
                accessibilityRole="radio"
                accessibilityLabel={`Speed ${replaySpeedLabel(v)}`}
                accessibilityState={{ selected: on, disabled: !controllable }}
                disabled={!controllable}
                onPress={() => !on && p.onSpeedChange(v)}
                hitSlop={{ top: 4, bottom: 4 }}
                style={[s.speed, on && { backgroundColor: RB.chosen }, !controllable && s.disabled]}
              >
                <Text style={[s.speedText, { color: on ? UI.text : UI.textDim }]}>{replaySpeedLabel(v)}</Text>
              </Pressable>
            );
          })}
        </View>
      </View>
    </>
  );
}

const s = themed(() => StyleSheet.create({
  row: { height: 48, borderRadius: 24, backgroundColor: UI.panel, flexDirection: "row", alignItems: "center" },
  player: { padding: 2, gap: 2 },
  setup: { justifyContent: "center", gap: 8, paddingHorizontal: 16 },
  setupText: { color: UI.text, fontFamily: SANS_SEMI, fontSize: 13 },
  setupTime: { color: UI.textDim, fontFamily: MONO, fontSize: 13, fontVariant: ["tabular-nums"] },
  round: { width: 44, height: 44, borderRadius: 22, alignItems: "center", justifyContent: "center" },
  info: { flex: 1, minWidth: 0, height: 44, borderRadius: 22, flexDirection: "row", alignItems: "center", gap: 10, paddingLeft: 6, paddingRight: 16 },
  infoDay: { color: UI.textDim, fontFamily: SANS_SEMI, fontSize: 12 },
  infoTime: { color: UI.text, fontFamily: MONO, fontWeight: "600", fontSize: 14, fontVariant: ["tabular-nums"] },
  progressLine: { flex: 1, minWidth: 0, height: 16 },
  lineTrack: { position: "absolute", left: 0, right: 0, top: 6, height: 4, borderRadius: 2, overflow: "hidden", flexDirection: "row", gap: 1 },
  linePlayed: { position: "absolute", left: 0, top: 6, height: 4, borderTopLeftRadius: 2, borderBottomLeftRadius: 2, backgroundColor: UI.accent },
  lineDot: { position: "absolute", top: 0, width: 4, height: 4, marginLeft: -2, borderRadius: 2 },
  lineHead: { position: "absolute", top: 2, width: 3, height: 12, marginLeft: -1.5, borderRadius: 1.5, backgroundColor: UI.text },
  sheetScroll: { flexGrow: 0, flexShrink: 1 },
  sheetBody: { gap: 18, paddingTop: 4 },
  sheetBodyCover: { gap: 12 },
  sheetRow: { flexDirection: "row", alignItems: "center", gap: 12 },
  fields: { flexDirection: "row", gap: 8 },
  fieldsBeside: { flex: 2 },
  group: { gap: 8 },
  label: { color: UI.textFaint, fontFamily: SANS, fontSize: 12 },
  wrap: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
  grow: { flex: 1, minWidth: 0 },
  disabled: { opacity: 0.4 },
  play: { width: 48, height: 48, borderRadius: 14, alignItems: "center", justifyContent: "center", backgroundColor: UI.accent },
  start: { marginTop: 14, height: 48, borderRadius: 14, flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 8, backgroundColor: UI.accent },
  startText: { color: UI.accentFg, fontFamily: SANS_SEMI, fontSize: 16 },
  time: { color: UI.text, fontFamily: MONO, fontSize: 28, lineHeight: 32, fontVariant: ["tabular-nums"] },
  progress: { color: UI.textDim, fontFamily: SANS, fontSize: 13 },
  control: { height: 44, paddingHorizontal: 10, borderRadius: 12, backgroundColor: RB.control, flexDirection: "row", alignItems: "center", gap: 6, minWidth: 0 },
  // Sized so "Thu, Oct 15" and "FXLO $0.8475" both read in full on the cover screen (322 dp).
  dayControl: { flex: 1.05, minWidth: 0 },
  controlText: { color: UI.text, fontFamily: SANS, fontSize: 13, flexShrink: 1 },
  note: { color: UI.textDim, fontFamily: SANS, fontSize: 11 },
  chip: { height: 44, borderRadius: 12, paddingHorizontal: 12, flexGrow: 1, flexBasis: "46%", backgroundColor: RB.control, flexDirection: "row", alignItems: "center", gap: 8 },
  chipInline: { flexGrow: 0, flexBasis: "auto" },
  chipDot: { width: 6, height: 6, borderRadius: 3 },
  chipText: { color: RB.secondaryText, fontFamily: SANS, fontSize: 13, flexShrink: 1 },
  speeds: { flexDirection: "row", padding: 3, gap: 2, backgroundColor: RB.control, borderRadius: 12, alignSelf: "stretch" },
  speed: { flex: 1, height: 38, alignItems: "center", justifyContent: "center", borderRadius: 9 },
  speedText: { fontFamily: SANS_SEMI, fontSize: 13, fontVariant: ["tabular-nums"] },
  scrubber: { position: "relative" },
  empty: { borderRadius: 8, backgroundColor: RB.control, alignItems: "center", justifyContent: "center" },
  bands: { position: "absolute", left: 0, right: 0, top: 0, bottom: 18, flexDirection: "row", borderRadius: 8, overflow: "hidden" },
  band: { height: "100%" },
  bandLabel: { position: "absolute", left: 4, right: 4, top: 6, textAlign: "center", color: UI.text, fontFamily: SANS_SEMI, fontSize: 11 },
  bars: { position: "absolute", left: 0, right: 0, bottom: 18, height: 50, flexDirection: "row", alignItems: "flex-end", gap: 1, paddingHorizontal: 2 },
  bar: { flex: 1, borderTopLeftRadius: 2, borderTopRightRadius: 2 },
  ticks: { position: "absolute", left: 0, right: 0, bottom: 0, height: 14 },
  tick: { position: "absolute", top: 0, width: 34, color: RB.tick, fontFamily: MONO, fontSize: 10 },
  dotHit: { position: "absolute", top: 16, width: 20, height: 20, alignItems: "center", justifyContent: "center" },
  dot: { width: 8, height: 8, borderRadius: 4 },
  head: { position: "absolute", top: 0, bottom: 14, width: 0 },
  headLine: { position: "absolute", top: -4, bottom: 0, left: -1, width: 2, borderRadius: 1, backgroundColor: UI.text },
  handle: { position: "absolute", top: -10, left: -10, width: 20, height: 20, borderRadius: 10, backgroundColor: UI.text, shadowColor: "#000", shadowOpacity: 0.4, shadowRadius: 8, shadowOffset: { width: 0, height: 2 }, elevation: 4 },
  tip: { position: "absolute", flexDirection: "row", gap: 8, paddingHorizontal: 8, paddingVertical: 5, borderRadius: 8, backgroundColor: RB.tip, elevation: 6 },
  tipText: { color: UI.text, fontFamily: SANS, fontSize: 11 },
}));
