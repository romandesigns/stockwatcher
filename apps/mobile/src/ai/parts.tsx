import { Icon, themed, UI, useThemeVersion, type IconProps } from "@stockwatcher/chart-native";
import { aiCheck, aiChgTone, aiFill, aiMarkTone, aiModelTag, aiPct, type AiChannel, type AiPanelMessage, type AiPickState, type AiPickWire, type AiReasonWire } from "@stockwatcher/shared";
import { useCallback, useSyncExternalStore } from "react";
import { Pressable, StyleSheet, Text, View, type StyleProp, type ViewStyle } from "react-native";

import { fonts } from "../theme";
import { showToast } from "../ui/toast";

// Small pieces the AI picks card, full view and sheet share. Two-tone icons (one colour, the
// secondary at chart-core's 40 %) through chart-native's Icon, as every icon in the app.

type IconDef = NonNullable<IconProps["def"]>;
type Role = "primary" | "secondary";
const path = (d: string, role: Role, paint: "stroke" | "fill" = "stroke") => ({ d, role, paint });
const def = (paths: ReturnType<typeof path>[]): IconDef => ({ w: 16, h: 16, strokeWidth: 1.5, paths });
const dot = (cx: number, cy: number, r: number) => `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0z`;

/** One glyph per reason id the server sends (shared/ai.ts AI_REASON_IDS). */
const REASON_ICONS: Record<string, IconDef> = {
  // Volume building: rising bars, the tallest primary.
  volume: def([path("M4 13v-3M8 13V8", "secondary"), path("M12 13V4", "primary")]),
  // Momentum: speed lines and the moving dot.
  momentum: def([path("M2.5 4.5h10M2.5 8h7", "secondary"), path("M2.5 11.5h6", "primary"), path(dot(12, 11.5, 1.6), "primary", "fill")]),
  // Trend: a rising line over its area.
  trend: def([path("M2 13.5 6 9l3 2 5-6V13.5z", "secondary", "fill"), path("M2 13.5 6 9l3 2 5-6", "primary")]),
  // Near the highs: an arrow up to a ceiling.
  highs: def([path("M3 2.5h10", "secondary"), path("M8 13.5V6M5 9l3-3 3 3", "primary")]),
  // Gap: two blocks with the gap between.
  gap: def([path("M2.5 9.5h4v4h-4z", "secondary", "fill"), path("M9.5 2.5h4v5h-4z", "primary")]),
  // History: the counter-clockwise arrow round a clock hand.
  history: def([path("M8 5.5V8l2 1.5", "secondary"), path("M3 8a5 5 0 1 0 1.5-3.6M3 2.5v2.5h2.5", "primary")]),
  // Time of day: a clock.
  time: def([path(dot(8, 8, 5.5), "secondary"), path("M8 5v3h2.5", "primary")]),
};
const REASON_FALLBACK = def([path(dot(8, 8, 5.5), "secondary", "fill"), path(dot(8, 8, 2), "primary", "fill")]);

/** The AI mark: a four-point sparkle and its small companion. */
export const SPARKLE: IconDef = def([path("M12.5 2v3M11 3.5h3", "secondary"), path("M7 3.5 8.2 7.8 12.5 9 8.2 10.2 7 14.5 5.8 10.2 1.5 9 5.8 7.8z", "primary", "fill")]);

export function ReasonGlyph({ id, color, size = 14 }: { id: string; color?: string; size?: number }) {
  useThemeVersion();
  return <Icon def={REASON_ICONS[id] ?? REASON_FALLBACK} color={color ?? UI.textDim} size={size} />;
}

/** A reason glyph on its own small tile (the full view's chips). */
export function ReasonTile({ reason }: { reason: AiReasonWire }) {
  useThemeVersion();
  return (
    <View style={styles.tile} accessible accessibilityLabel={reason.label}>
      <ReasonGlyph id={reason.id} />
    </View>
  );
}

export function useAi(channel: AiChannel) {
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  return useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
}

export function chgColor(chg: number | null | undefined): string {
  const t = aiChgTone(chg);
  return t === "good" ? UI.good : t === "critical" ? UI.critical : UI.textDim;
}

/** The odds bar: the top pick's spends the accent (its track a step off the raised row), every other one stays neutral. */
export function OddsBar({ prob, top, height = 4, style }: { prob: number | null; top: boolean; height?: number; style?: StyleProp<ViewStyle> }) {
  useThemeVersion();
  return (
    <View style={[styles.track, { height, borderRadius: height / 2 }, top && { backgroundColor: UI.row }, style]}>
      <View style={{ width: `${aiFill(prob) * 100}%`, height, borderRadius: height / 2, backgroundColor: top ? UI.accent : UI.textFaint }} />
    </View>
  );
}

/**
 * What the AI said against what happened: two bars on one scale, above the picks, so its odds are
 * never read without their record. The figures are the server's (ai.panel `check`).
 */
export function CheckBars({ panel }: { panel: AiPanelMessage | null }) {
  useThemeVersion();
  const c = aiCheck(panel);
  if (!c) return null;
  return (
    <View style={styles.check} accessible accessibilityLabel={`The AI said ${aiPct(c.said)}, it happened ${aiPct(c.happened)}. ${c.caption}`}>
      <CheckBar label="AI said" value={c.said} color={UI.textFaint} />
      <CheckBar label="Happened" value={c.happened} color={UI.text} />
      <Text style={styles.checkCaption}>{c.caption}</Text>
    </View>
  );
}

function CheckBar({ label, value, color }: { label: string; value: number; color: string }) {
  return (
    <View style={styles.checkRow}>
      <Text style={styles.checkLabel}>{label}</Text>
      <View style={styles.checkTrack}>
        <View style={{ width: `${value * 100}%`, height: 10, borderRadius: 5, backgroundColor: color }} />
      </View>
      <Text style={styles.checkPct}>{aiPct(value)}</Text>
    </View>
  );
}

export function BetaChip() {
  useThemeVersion();
  return (
    <View style={styles.chip}>
      <Text style={styles.chipText}>Beta</Text>
    </View>
  );
}

/**
 * The model's version tag ("v1"), faint, after the Beta chip. A tap shows the server's tooltip
 * (what the number means, trained-through date) as the app's quiet toast; touch has no hover.
 */
export function VersionTag({ panel }: { panel: AiPanelMessage | null }) {
  useThemeVersion();
  const tag = aiModelTag(panel);
  if (!tag) return null;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`AI model ${tag.label}`}
      accessibilityHint={tag.tooltip || undefined}
      disabled={!tag.tooltip}
      onPress={() => showToast(tag.tooltip)}
      hitSlop={12}
      style={styles.version}
    >
      <Text style={styles.versionText}>{tag.label}</Text>
    </Pressable>
  );
}

/** "This week" and the hit/miss squares, oldest first, with the server's counts line. */
export function WeekMarks({ marks, counts, stacked }: { marks: readonly AiPickState[]; counts: string; stacked?: boolean }) {
  useThemeVersion();
  const tone = (m: AiPickState) => {
    const t = aiMarkTone(m);
    return t === "good" ? UI.good : t === "critical" ? UI.critical : UI.raised;
  };
  if (marks.length === 0 && !counts) return null;
  return (
    <View style={[styles.week, stacked && styles.weekStacked]} accessible accessibilityLabel={`This week: ${counts}`}>
      <View style={styles.weekLine}>
        <Text style={styles.weekLabel}>This week</Text>
        <View style={styles.marks}>
          {marks.map((m, i) => (
            <View key={i} style={[styles.mark, { backgroundColor: tone(m) }]} />
          ))}
        </View>
      </View>
      {!!counts && <Text style={[styles.counts, !stacked && { marginLeft: "auto" }]}>{counts}</Text>}
    </View>
  );
}

/** The accessible one-line summary of a pick row. */
export function pickA11y(p: AiPickWire, odds: string, price: string, chg: string): string {
  const why = p.reasons.map((r) => r.label).join(", ");
  return `${p.symbol} ${price} ${chg}, odds ${odds}${why ? `, ${why}` : ""}`;
}

const styles = themed(() =>
  StyleSheet.create({
    tile: { width: 28, height: 28, borderRadius: 8, alignItems: "center", justifyContent: "center", backgroundColor: UI.raised },
    track: { alignSelf: "stretch", backgroundColor: UI.raised, overflow: "hidden" },
    check: { borderRadius: 12, backgroundColor: UI.row, padding: 12, gap: 8 },
    checkRow: { flexDirection: "row", alignItems: "center", gap: 10 },
    checkLabel: { width: 66, color: UI.textDim, fontFamily: fonts.regular, fontSize: 13 },
    checkTrack: { flex: 1, height: 10, borderRadius: 5, backgroundColor: UI.bg, overflow: "hidden" },
    checkPct: { width: 42, textAlign: "right", color: UI.text, fontFamily: fonts.semibold, fontSize: 15, fontVariant: ["tabular-nums"] },
    checkCaption: { color: UI.textFaint, fontFamily: fonts.regular, fontSize: 12, fontVariant: ["tabular-nums"] },
    chip: { borderRadius: 6, paddingHorizontal: 7, paddingVertical: 2, backgroundColor: UI.raised },
    chipText: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 11 },
    version: { minHeight: 24, justifyContent: "center", paddingHorizontal: 2 },
    versionText: { color: UI.textFaint, fontFamily: fonts.regular, fontSize: 11, fontVariant: ["tabular-nums"] },
    week: { flexDirection: "row", alignItems: "center", flexWrap: "wrap", gap: 8 },
    weekStacked: { flexDirection: "column", alignItems: "flex-start", gap: 6 },
    weekLine: { flexDirection: "row", alignItems: "center", gap: 8, flexShrink: 1 },
    weekLabel: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 12 },
    marks: { flexDirection: "row", flexWrap: "wrap", gap: 4, flexShrink: 1 },
    mark: { width: 11, height: 11, borderRadius: 3 },
    counts: { color: UI.textFaint, fontFamily: fonts.regular, fontSize: 12, fontVariant: ["tabular-nums"] },
  }),
);
