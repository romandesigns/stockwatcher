import { money, practiceOrder, practiceQuestion, practiceSize, type PracticeOrder } from "@stockwatcher/app-state";
import { formatPrice, formatSize } from "@stockwatcher/chart-core";
import { Sheet, themed, UI, useThemeVersion, type ChartTrading } from "@stockwatcher/chart-native";
import { useMemo, useState, type ReactNode } from "react";
import { StyleSheet, Text, View } from "react-native";

import { useApp } from "../state/store";
import { colors, fonts } from "../theme";
import { SheetButton } from "./parts";

interface Asked {
  order: PracticeOrder;
  last: () => number | null;
}

/**
 * The practice screen's trading with the Trades options applied (the web's usePracticeTrading): the
 * size a new order starts from, its stop and target, and the question before it is sent. Only this
 * screen wraps its trading, so live orders never change.
 */
export function usePracticeTrading(trading: ChartTrading, reducedMotion: boolean): { trading: ChartTrading; confirm: ReactNode } {
  const options = useApp((s) => s.practiceTrading);
  const cash = useApp((s) => s.simulatorCash);
  const [asked, setAsked] = useState<Asked | null>(null);
  // Closing keeps the words while the sheet slides away.
  const [open, setOpen] = useState(false);
  const wrapped = useMemo<ChartTrading>(
    () => ({
      ...trading,
      sizeFor: (symbol, side, price) => practiceSize(options, trading.state, cash, symbol, side, price),
      onPlace: (order, last = () => null) => {
        if (!options.confirm) return trading.onPlace(practiceOrder(options, order, last(), trading.state));
        setAsked({ order, last });
        setOpen(true);
      },
    }),
    [trading, options, cash],
  );
  const order = asked && practiceOrder(options, asked.order, asked.last(), trading.state);
  const verb = order?.side === "sell" ? "Sell" : "Buy";
  const send = () => {
    if (asked) trading.onPlace(practiceOrder(options, asked.order, asked.last(), trading.state));
    setOpen(false);
  };
  const confirm = (
    <Sheet open={open} onClose={() => setOpen(false)} title={order ? `${verb} ${formatSize(order.qty)} ${order.symbol}?` : ""} reducedMotion={reducedMotion}>
      {order && asked && <Question order={order} last={asked.last()} />}
      <View style={s.pair}>
        <SheetButton label="Cancel" onPress={() => setOpen(false)} />
        <SheetButton primary label={verb} onPress={send} />
      </View>
    </Sheet>
  );
  return { trading: wrapped, confirm };
}

function Question({ order: o, last }: { order: PracticeOrder; last: number | null }) {
  useThemeVersion();
  const { entry, cost, target, stop } = practiceQuestion(o, last);
  const exit = (name: string, amount: number | null, price: number | undefined, color: string, backgroundColor: string) =>
    amount !== null &&
    price !== undefined && (
      <View accessible style={[s.exit, { backgroundColor }]}>
        <Text style={[s.exitName, { color }]}>{name}</Text>
        <Text style={[s.exitAmount, { color }]}>{money(amount)}</Text>
        <Text style={[s.exitName, { color }]}>${formatPrice(price)}</Text>
      </View>
    );
  return (
    <View style={s.question}>
      <Text style={s.about}>
        {o.orderType === "market" ? "Now" : `${o.orderType === "limit" ? "Limit" : "Stop"} $${formatPrice(entry ?? 0)}`}
        {cost !== null && ` · about $${cost.toLocaleString("en-US", { maximumFractionDigits: 2 })}`}
      </Text>
      {o.bracket && (
        <View style={s.pair}>
          {exit("Target", target, o.bracket.takeProfit, UI.good, colors.goodBg)}
          {exit("Stop", stop, o.bracket.stopLoss, UI.critical, colors.criticalBg)}
        </View>
      )}
    </View>
  );
}

const s = themed(() => StyleSheet.create({
  question: { gap: 12, paddingBottom: 14, marginTop: -6 },
  about: { color: UI.textDim, fontSize: 14, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  pair: { flexDirection: "row", gap: 8 },
  exit: { flex: 1, borderRadius: 12, paddingHorizontal: 12, paddingVertical: 10, gap: 2 },
  exitName: { fontSize: 12, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  exitAmount: { fontSize: 17, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
}));
