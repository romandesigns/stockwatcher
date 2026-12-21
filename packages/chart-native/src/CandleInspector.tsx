import { themed, useThemeVersion } from "./liveTheme.ts";
import { describeSlot, type Slot, type Timeframe } from "@stockwatcher/chart-core";
import { StyleSheet, Text, View, type StyleProp, type ViewStyle } from "react-native";
import { UI } from "./ui.tsx";

const CHANGE = themed(() => ({ up: UI.good, down: UI.critical, flat: UI.textDim } as const));

/**
 * The inspected candle on one line, the phone's twin of chart-web's
 * CandleInspector: `09:42  O 3.19  H 3.19  L 3.16  C 3.18  −0.31%`, faint
 * labels, coloured change, "Live" while the candle is forming. Screen
 * readers get the full sentence, not the abbreviations.
 */
/** `formingLabel`: the forming candle's tag, "Live" by default; the practice page says "Forming" (a replay, not the live market). */
export function CandleInspector({ slot, timeframe, style, formingLabel = "Live" }: { slot: Slot | null | undefined; timeframe: Timeframe; style?: StyleProp<ViewStyle>; formingLabel?: string }) {
  useThemeVersion();
  if (!slot) return <Text style={[s.faint, s.line, style]}>Waiting for data…</Text>;
  const info = describeSlot(slot, timeframe);
  return (
    // A gap's note stays on the time's line, cut short, rather than wrapping out of a one-line strip.
    <View style={[s.row, info.kind === "gap" && s.oneLine, style]} accessible accessibilityLabel={info.summary}>
      <Text style={[s.mono, s.dim]}>{info.time}</Text>
      {info.kind === "gap" ? (
        <Text style={[s.faint, s.shrink]} numberOfLines={1}>{`No candle: ${info.note}`}</Text>
      ) : (
        <>
          {info.ohlc.map((r) => (
            <Text key={r.k} style={s.mono}>
              <Text style={s.faint}>{r.k} </Text>
              {r.v}
            </Text>
          ))}
          {info.change && <Text style={[s.mono, { color: CHANGE[info.change.dir] }]}>{info.change.text}</Text>}
          {info.forming && (
            <View style={s.live}>
              <View style={s.dot} />
              <Text style={s.liveText}>{formingLabel}</Text>
            </View>
          )}
        </>
      )}
    </View>
  );
}

/** One readout line's height (dp): the 10 pt figures at a fixed line height, so lines never shift. */
export const READOUT_LINE_H = 14;
/** A 10 pt tabular figure or letter, rounded up: the estimate must never say one line when it takes two. */
const CHAR_W = 6.2;
const GAP = 7;

/**
 * How many lines the readout needs at `width` dp: 1 or 2 (owner's Fold, 2026-12-20: on a narrow
 * chart the one-line readout wrapped over the candles and the high/low labels, "C 0.5964 0+6.20%1").
 * The chart reserves this many lines above its plot, so the readout never sits on the drawing.
 * Estimated from the newest candle's figures with the change at its widest (−00.00 %) and the
 * forming tag always counted, so the answer only moves when the ticker's price takes another digit,
 * never while the candles tick or the person inspects an older one (no layout jump).
 */
export function readoutLines(slot: Slot | null | undefined, timeframe: Timeframe, formingLabel: string, width: number): 1 | 2 {
  if (!slot || slot.kind !== "candle" || width <= 0) return 1;
  const info = describeSlot(slot, timeframe);
  const parts = [info.time.length, ...info.ohlc.map((r) => r.k.length + 1 + r.v.length), "−00.00%".length].map((n) => n * CHAR_W);
  const forming = 5 + 4 + formingLabel.length * 5.6;
  const need = parts.reduce((a, b) => a + b, 0) + forming + GAP * parts.length;
  return need <= width ? 1 : 2;
}

const s = themed(() => StyleSheet.create({
  row: { flexDirection: "row", alignItems: "baseline", columnGap: GAP, rowGap: 0, flexWrap: "wrap" },
  line: { fontSize: 10, lineHeight: READOUT_LINE_H },
  oneLine: { flexWrap: "nowrap" },
  shrink: { flexShrink: 1, minWidth: 0 },
  mono: { color: UI.text, fontSize: 10, lineHeight: READOUT_LINE_H, fontVariant: ["tabular-nums"] },
  dim: { color: UI.textDim },
  faint: { color: UI.textFaint, fontSize: 10, lineHeight: READOUT_LINE_H },
  live: { flexDirection: "row", alignItems: "center", gap: 4, alignSelf: "center" },
  dot: { width: 5, height: 5, borderRadius: 2.5, backgroundColor: UI.warning },
  liveText: { color: UI.warning, fontSize: 9, fontWeight: "500" },
}));
