import { inPeriod, money, ofOutcome, performanceOf, PERIODS, totalOf, type Bar, type Outcome, type Performance, type Period } from "@stockwatcher/app-state";
import type { IconName, PaperTrade } from "@stockwatcher/chart-core";
import { Icon, playHaptic, Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { useMemo, useState, type ReactNode } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View, type GestureResponderEvent } from "react-native";
import Svg, { Circle, Line, Path, Rect } from "react-native-svg";

import { fonts } from "../theme";
import { Choice, count, IconTile, Rows, tone, TradeLines } from "./parts";

/** From these content widths the parts sit side by side (the Fold unfolded, a phone on its side). */
const TWO_UP = 560;
const THREE_UP = 900;
const GAP = 24;
const HISTORY_HEIGHT = 280;

/**
 * How the past practice trades went, on the phone (the web's TradePerformance, owner 2026-12-27): a
 * sheet of one height; the history is a box in it that scrolls by itself. Dragging a finger along
 * a chart reads its values.
 */
export function PerformanceSheet({ open, onClose, trades, reducedMotion }: { open: boolean; onClose: () => void; trades: readonly PaperTrade[]; reducedMotion: boolean }) {
  return (
    <Sheet open={open} onClose={onClose} title="Performance" reducedMotion={reducedMotion} tall>
      {open && <Body trades={trades} />}
    </Sheet>
  );
}

function Body({ trades }: { trades: readonly PaperTrade[] }) {
  useThemeVersion();
  const [period, setPeriod] = useState<Period>("all");
  const [symbol, setSymbol] = useState<string | null>(null);
  const [now] = useState(Date.now);
  const [width, setWidth] = useState(0);
  const list = useMemo(() => inPeriod(trades, period, now), [trades, period, now]);
  const p = useMemo(() => performanceOf(list), [list]);
  // A stock picked in another period may have no trade in this one.
  const picked = symbol !== null && p.stocks.some((x) => x.symbol === symbol) ? symbol : null;
  const two = width >= TWO_UP;
  const plots = width >= THREE_UP ? 3 : two ? 2 : 1;
  const plotWidth = (width - GAP * (plots - 1)) / plots;
  return (
    <View style={{ flex: 1, gap: 14 }}>
      <Choice label="Trades counted" value={period} options={PERIODS} onPick={setPeriod} fill={!two} />
      <ScrollView showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} style={{ flex: 1 }} contentContainerStyle={{ gap: GAP, paddingBottom: 8 }} onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
        {width > 0 &&
          (list.length === 0 ? (
            <Text style={s.empty}>{period === "week" && trades.length > 0 ? "No trades this week" : "No trades yet"}</Text>
          ) : (
            <>
              <View style={two ? s.beside : { gap: 20 }}>
                <Result p={p} style={two ? { width: 220 } : undefined} />
                <Plot name="Running result" bars={p.curve} read={(b) => `${b.label} · ${money(b.value)}`} edges width={two ? width - 220 - GAP : width}>
                  {(at, w) => <Curve bars={p.curve} at={at} width={w} height={two ? 180 : 150} />}
                </Plot>
              </View>
              <View style={s.tiles}>
                <Tile four={two} icon="averageWin" label="Average win" value={p.averageWin} />
                <Tile four={two} icon="averageLoss" label="Average loss" value={p.averageLoss} />
                <Tile four={two} icon="bestTrade" label="Best trade" value={p.best} />
                <Tile four={two} icon="worstTrade" label="Worst trade" value={p.worst} />
              </View>
              <View style={s.plots}>
                <Plot name="By day" bars={p.days} read={(b) => `${b.label} · ${money(b.value)}`} width={plotWidth}>
                  {(at, w) => <Bars bars={p.days} at={at} width={w} signed />}
                </Plot>
                <Plot name="Trades by hour" bars={p.hours} read={(b) => `${b.label} · ${count(b.value)}`} width={plotWidth}>
                  {(at, w) => <Bars bars={p.hours} at={at} width={w} />}
                </Plot>
                <Stocks p={p} picked={picked} width={plots === 3 ? plotWidth : width} onPick={(x) => setSymbol(x === picked ? null : x)} />
              </View>
              <History trades={list} symbol={picked} wide={two} onClear={() => setSymbol(null)} />
            </>
          ))}
      </ScrollView>
    </View>
  );
}

export const Title = ({ children }: { children: string }) => (
  <Text accessibilityRole="header" style={s.title}>
    {children}
  </Text>
);

function Result({ p, style }: { p: Performance; style?: { width: number } }) {
  useThemeVersion();
  return (
    <View style={style}>
      <Text style={s.quiet}>Result</Text>
      <Text numberOfLines={1} adjustsFontSizeToFit style={[s.big, { color: tone(p.total) }]}>
        {money(p.total)}
      </Text>
      <View style={s.wonLine}>
        <Text style={s.won}>{p.rate ?? 0}% won</Text>
        <Text style={s.quiet}>
          {p.won} won · {p.lost} lost
        </Text>
      </View>
      <View style={s.meter}>
        <View style={{ flex: p.won, borderRadius: 4, backgroundColor: UI.good }} />
        <View style={{ flex: p.lost, borderRadius: 4, backgroundColor: UI.critical }} />
      </View>
    </View>
  );
}

function Tile({ icon, label, value, four }: { icon: IconName; label: string; value: number; four: boolean }) {
  useThemeVersion();
  return (
    <View accessible style={[s.tile, { flexBasis: four ? "20%" : "40%" }]}>
      <IconTile name={icon} color={tone(value)} size={34} />
      <View style={{ flex: 1, minWidth: 0 }}>
        <Text numberOfLines={1} style={s.tileLabel}>
          {label}
        </Text>
        <Text numberOfLines={1} adjustsFontSizeToFit style={s.tileValue}>
          {money(value)}
        </Text>
      </View>
    </View>
  );
}

/** A chart with its title, and beside it what the bar or point under the finger says. A vertical drag still scrolls the sheet. */
export function Plot({ name, bars, read, edges = false, width, children }: { name: string; bars: readonly Bar[]; read: (b: Bar) => string; edges?: boolean; width: number; children: (at: number | null, width: number) => ReactNode }) {
  useThemeVersion();
  const [at, setAt] = useState<number | null>(null);
  const n = bars.length;
  const shown = at !== null && at < n ? at : null;
  const point = (e: GestureResponderEvent) => {
    const f = Math.min(1, Math.max(0, e.nativeEvent.locationX / width));
    setAt(edges ? Math.round(f * (n - 1)) : Math.min(n - 1, Math.floor(f * n)));
  };
  const last = bars[n - 1];
  return (
    <View style={{ width }}>
      <View style={s.plotHead}>
        <Title>{name}</Title>
        <Text numberOfLines={1} style={s.read}>
          {shown !== null && read(bars[shown]!)}
        </Text>
      </View>
      <View
        accessible
        accessibilityRole="image"
        accessibilityLabel={`${name}: ${n > 24 && last ? `${n} values, last ${read(last)}` : bars.map(read).join(", ")}`}
        onStartShouldSetResponder={() => true}
        onResponderGrant={point}
        onResponderMove={point}
      >
        {/* The touch's position is the pressed view's own, so the drawing takes no touches. */}
        <View pointerEvents="none">{children(shown, width)}</View>
      </View>
    </View>
  );
}

/** The running result as a line over its area, zero dashed. */
export function Curve({ bars, at, width, height }: { bars: readonly Bar[]; at: number | null; width: number; height: number }) {
  useThemeVersion();
  const values = bars.map((b) => b.value);
  const [low, high] = [Math.min(...values), Math.max(...values)];
  // 6 at the sides and 8 above and below keep the end dot whole.
  const x = (i: number) => 6 + (i / Math.max(1, bars.length - 1)) * (width - 12);
  const y = (v: number) => 8 + ((high - v) / (high - low || 1)) * (height - 16);
  const line = values.map((v, i) => `${x(i).toFixed(1)} ${y(v).toFixed(1)}`).join("L");
  const mark = at ?? bars.length - 1;
  const zero = y(0);
  return (
    <View style={{ height }}>
      <Svg width={width} height={height}>
        <Path d={`M${line}L${x(bars.length - 1)} ${height}L6 ${height}Z`} fill={UI.accent} fillOpacity={0.1} />
        <Line x1={0} x2={width} y1={zero} y2={zero} stroke={UI.textFaint} strokeOpacity={0.6} strokeDasharray="3 5" />
        <Path d={`M${line}`} fill="none" stroke={UI.accent} strokeWidth={2} strokeLinejoin="round" />
        {at !== null && <Line x1={x(at)} x2={x(at)} y1={0} y2={height} stroke={UI.textDim} strokeOpacity={0.5} />}
        <Circle cx={x(mark)} cy={y(values[mark]!)} r={5} fill={UI.accent} stroke={UI.panel} strokeWidth={2} />
      </Svg>
      {/* The line always starts at zero, so the label sits at its end, unless the line ends there too. */}
      {Math.abs(y(values.at(-1)!) - zero) > 20 && <Text style={[s.axis, { position: "absolute", right: 0, top: zero > height / 2 ? zero - 17 : zero + 2 }]}>$0</Text>}
    </View>
  );
}

const BARS_HEIGHT = 144;

/** One bar a value, from a zero line. `signed`: gains green above it, losses red below; else plain counts. */
function Bars({ bars, at, width, signed = false }: { bars: readonly Bar[]; at: number | null; width: number; signed?: boolean }) {
  useThemeVersion();
  const high = Math.max(0, ...bars.map((b) => b.value));
  const low = Math.min(0, ...bars.map((b) => b.value));
  const scale = BARS_HEIGHT / (high - low || 1);
  const zero = high * scale;
  const slot = width / bars.length;
  const w = Math.max(2, Math.min(30, slot * 0.78));
  // About as many labels as fit, always the first.
  const every = Math.ceil(bars.length / Math.max(1, Math.floor(width / (signed ? 58 : 34))));
  return (
    <View>
      <Svg width={width} height={BARS_HEIGHT}>
        <Line x1={0} x2={width} y1={zero} y2={zero} stroke={UI.textFaint} strokeOpacity={0.4} />
        {bars.map((b, i) => {
          if (b.value === 0) return null;
          const h = Math.max(3, Math.abs(b.value) * scale);
          return <Rect key={b.label + i} x={slot * (i + 0.5) - w / 2} y={b.value < 0 ? zero : zero - h} width={w} height={h} rx={Math.min(3, w / 2)} fill={b.value < 0 ? UI.critical : signed ? UI.good : UI.textDim} opacity={at !== null && at !== i ? 0.4 : 1} />;
        })}
      </Svg>
      <View style={s.labels}>
        {bars.map((b, i) =>
          i % every === 0 ? (
            <Text key={b.label + i} numberOfLines={1} style={[s.axis, { position: "absolute" }, every === 1 ? { left: slot * i, width: slot, textAlign: "center" } : { left: slot * i }]}>
              {b.label}
            </Text>
          ) : null,
        )}
      </View>
    </View>
  );
}

function Stocks({ p, picked, width, onPick }: { p: Performance; picked: string | null; width: number; onPick: (symbol: string) => void }) {
  useThemeVersion();
  const low = Math.min(0, ...p.stocks.map((x) => x.result));
  const span = Math.max(0, ...p.stocks.map((x) => x.result)) - low || 1;
  return (
    <View style={{ width }}>
      <View style={s.plotHead}>
        <Title>By stock</Title>
      </View>
      {/* More stocks than fit scroll; the cut row says so. */}
      <Rows
        label="By stock"
        items={p.stocks}
        height={Math.min(218, p.stocks.length * 48 - 4)}
        render={(x) => (
          <Pressable
            key={x.symbol}
            accessibilityRole="button"
            accessibilityState={{ selected: picked === x.symbol }}
            accessibilityLabel={`${x.symbol}, ${money(x.result)}, ${count(x.trades)}`}
            onPress={() => {
              playHaptic("selection");
              onPick(x.symbol);
            }}
            style={({ pressed }) => [s.stock, (pressed || picked === x.symbol) && { backgroundColor: UI.raised }]}
          >
            <Text numberOfLines={1} style={s.stockName}>
              {x.symbol}
            </Text>
            <View style={s.stockTrack}>
              <View style={{ position: "absolute", top: 0, bottom: 0, minWidth: 2, borderRadius: 3, left: `${((Math.min(x.result, 0) - low) / span) * 100}%`, width: `${(Math.abs(x.result) / span) * 100}%`, backgroundColor: x.result < 0 ? UI.critical : UI.good }} />
            </View>
            <Text style={s.stockValue}>{money(x.result)}</Text>
          </Pressable>
        )}
      />
    </View>
  );
}

const OUTCOMES = [
  ["all", "All"],
  ["won", "Won"],
  ["lost", "Lost"],
] as const;

function History({ trades, symbol, wide, onClear }: { trades: readonly PaperTrade[]; symbol: string | null; wide: boolean; onClear: () => void }) {
  useThemeVersion();
  const [outcome, setOutcome] = useState<Outcome>("all");
  const rows = useMemo(() => ofOutcome(trades, outcome, symbol), [trades, outcome, symbol]);
  const total = totalOf(rows);
  const choice = <Choice label="Trades shown" value={outcome} options={OUTCOMES} onPick={setOutcome} fill={!wide} />;
  return (
    <View style={{ gap: 8 }}>
      {/* One height with and without the stock's chip. */}
      <View style={s.historyHead}>
        <Title>History</Title>
        <Text accessibilityLiveRegion="polite" numberOfLines={1} style={[s.quiet, { flex: 1 }]}>
          {count(rows.length)} · <Text style={{ color: tone(total), fontFamily: fonts.semibold }}>{money(total)}</Text>
        </Text>
        {symbol && (
          <Pressable accessibilityRole="button" accessibilityLabel={`${symbol}: show every stock`} onPress={onClear} style={({ pressed }) => [s.clear, pressed && { opacity: 0.8 }]}>
            <Text style={s.won}>{symbol}</Text>
            <Icon name="clear" color={UI.textDim} size={12} />
          </Pressable>
        )}
        {wide && choice}
      </View>
      {!wide && choice}
      {/* One height whatever it holds: the owner wants the window no bigger than it is. */}
      {rows.length === 0 ? (
        <Text style={[s.quiet, { height: HISTORY_HEIGHT, padding: 12 }]}>None</Text>
      ) : (
        <Rows
          key={`${outcome}${symbol}`}
          label="Past trades"
          items={rows}
          height={HISTORY_HEIGHT}
          render={(t) => (
            <View key={t.id} accessible style={s.trade}>
              <TradeLines trade={t} />
            </View>
          )}
        />
      )}
    </View>
  );
}

const s = themed(() => StyleSheet.create({
  empty: { color: UI.textFaint, fontSize: 14, fontFamily: fonts.regular, textAlign: "center", paddingVertical: 80 },
  beside: { flexDirection: "row", alignItems: "center", gap: GAP },
  title: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  quiet: { color: UI.textDim, fontSize: 13, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  big: { fontSize: 40, lineHeight: 50, fontFamily: fonts.semibold, letterSpacing: -1, fontVariant: ["tabular-nums"] },
  wonLine: { flexDirection: "row", justifyContent: "space-between", alignItems: "baseline", gap: 8, marginTop: 8, marginBottom: 6 },
  won: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  meter: { flexDirection: "row", gap: 2, height: 12, borderRadius: 4, overflow: "hidden", backgroundColor: UI.raised },
  tiles: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
  tile: { flexGrow: 1, minWidth: 0, flexDirection: "row", alignItems: "center", gap: 10, padding: 10, borderRadius: 12, backgroundColor: UI.row },
  tileLabel: { color: UI.textDim, fontSize: 12, fontFamily: fonts.regular },
  tileValue: { color: UI.text, fontSize: 16, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  plots: { flexDirection: "row", flexWrap: "wrap", gap: GAP },
  plotHead: { flexDirection: "row", alignItems: "baseline", justifyContent: "space-between", gap: 12, marginBottom: 8 },
  read: { flexShrink: 1, color: UI.textDim, fontSize: 13, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  axis: { color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  labels: { height: 16, marginTop: 5 },
  stock: { height: 44, flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 8, borderRadius: 10 },
  stockName: { width: 52, color: UI.text, fontSize: 13, fontFamily: fonts.semibold },
  stockTrack: { flex: 1, height: 12 },
  stockValue: { width: 82, textAlign: "right", color: UI.text, fontSize: 13, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  historyHead: { flexDirection: "row", alignItems: "center", gap: 10, minHeight: 44 },
  clear: { flexDirection: "row", alignItems: "center", gap: 8, height: 44, paddingHorizontal: 12, borderRadius: 12, backgroundColor: UI.row },
  trade: { height: 48, flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 10, borderRadius: 10, backgroundColor: UI.row },
}));
