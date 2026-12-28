import { money } from "@stockwatcher/app-state";
import { formatEtDate, formatEtTime, formatPrice, formatSize, type IconName, type PaperTrade, type PaperTrades } from "@stockwatcher/chart-core";
import { Icon, playHaptic, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { memo, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import type { MobileFeed } from "../feed/serverFeed";
import { Collapse } from "../motion/Collapse";
import { fonts } from "../theme";
import { useTickerPress } from "../ui/useTickerPress";
import { count, Rows, tone, TradeLines } from "./parts";
import { PerformanceSheet } from "./PerformanceSheet";
import { TradeOptionsSheet } from "./TradeOptionsSheet";

const NONE: readonly PaperTrade[] = [];
/** Under this card width (the Fold's cover screen) the win rate is left to the Performance sheet rather than cut off. */
const RATE_MIN = 310;
/** Five rows and a half: the cut one says there is more. */
const LIST_HEIGHT = 286;

/**
 * The past practice trades (the web's Trades panel): how many, how many won and the total, with the
 * Performance and Trades options sheets. First on the practice cards and closed to one line, so the
 * options are in reach on the Fold's cover screen without pushing the alerts down; a tap on it
 * opens the list. Always shown, unlike the alert cards: with no trades yet it is where the size and
 * the stop are set.
 */
export function TradesCard({ past, feed, onPick, reducedMotion, startListed = false }: { past: PaperTrades | null; feed: MobileFeed; onPick: (symbol: string) => void; reducedMotion: boolean; /** Open on the list (its own sheet on a phone). */ startListed?: boolean }) {
  useThemeVersion();
  const [listed, setListed] = useState(startListed);
  const [width, setWidth] = useState(0);
  const [sheet, setSheet] = useState<"options" | "performance" | null>(null);
  const trades = past?.trades ?? NONE;
  const totals = past?.totals ?? { trades: 0, wins: 0, losses: 0, result: 0 };
  const decided = totals.wins + totals.losses;
  const won = decided > 0 ? `${Math.round((totals.wins / decided) * 100)}% won` : null;
  const close = () => setSheet(null);
  const button = (name: IconName, label: string, which: "options" | "performance") => (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ expanded: sheet === which }}
      onPress={() => {
        playHaptic("light");
        setSheet(which);
      }}
      style={({ pressed }) => [s.button, pressed && { backgroundColor: UI.row }]}
    >
      <Icon name={name} color={UI.textDim} size={18} />
    </Pressable>
  );
  return (
    <View style={s.card} onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
      <View style={s.head}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Trades: ${count(totals.trades)}${won ? `, ${won}` : ""}, total ${money(totals.result)}`}
          accessibilityState={{ expanded: listed }}
          disabled={trades.length === 0}
          onPress={() => setListed(!listed)}
          style={({ pressed }) => [s.summary, pressed && { backgroundColor: UI.row }]}
        >
          <Icon name="trades" color={UI.textDim} size={14} />
          <Text style={s.title}>Trades</Text>
          <Text numberOfLines={1} style={s.meta}>
            {width < RATE_MIN ? "" : (won ?? formatSize(totals.trades))}
          </Text>
          <Text style={[s.total, { color: tone(totals.result) }]}>{money(totals.result)}</Text>
          {trades.length > 0 && <Icon name={listed ? "chevronDown" : "chevronRight"} color={UI.textDim} size={12} />}
        </Pressable>
        {button("performance", "Performance", "performance")}
        {button("settings", "Trades options", "options")}
      </View>
      <Collapse open={listed && trades.length > 0} reducedMotion={reducedMotion}>
        <View style={s.list}>
          <Rows label="Past trades" items={trades} height={Math.min(LIST_HEIGHT, trades.length * 52 - 4)} render={(t) => <TradeRow key={t.id} trade={t} onPick={onPick} />} />
        </View>
      </Collapse>
      <TradeOptionsSheet open={sheet === "options"} onClose={close} feed={feed} trades={trades} reducedMotion={reducedMotion} />
      <PerformanceSheet open={sheet === "performance"} onClose={close} trades={trades} reducedMotion={reducedMotion} />
    </View>
  );
}

const TradeRow = memo(function TradeRow({ trade: t, onPick }: { trade: PaperTrade; onPick: (symbol: string) => void }) {
  useThemeVersion();
  const press = useTickerPress(t.symbol, () => onPick(t.symbol));
  const side = t.side === "buy" ? "Long" : "Short";
  const when = `${formatEtDate(t.closedAt)} ${formatEtTime(t.closedAt)}`;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${when}, ${t.symbol}, ${side.toLowerCase()} ${formatSize(t.qty)} shares, in at ${formatPrice(t.entry)}, out at ${formatPrice(t.exit)}, ${money(t.result)}`}
      accessibilityHint="Loads it into the selected chart; tap, then press and hold to copy"
      {...press}
      style={({ pressed }) => [s.row, pressed && { backgroundColor: UI.raised }]}
    >
      <TradeLines trade={t} />
    </Pressable>
  );
});

const s = themed(() => StyleSheet.create({
  card: { borderRadius: 14, backgroundColor: UI.panel, paddingHorizontal: 6, paddingVertical: 2 },
  head: { flexDirection: "row", alignItems: "center" },
  summary: { flex: 1, minWidth: 0, minHeight: 44, flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 6, borderRadius: 10 },
  title: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  meta: { flex: 1, color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  total: { fontSize: 13, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  button: { width: 44, height: 44, borderRadius: 12, alignItems: "center", justifyContent: "center" },
  list: { paddingHorizontal: 2, paddingTop: 2, paddingBottom: 6 },
  row: { height: 48, flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 10, borderRadius: 10, backgroundColor: UI.row },
}));
