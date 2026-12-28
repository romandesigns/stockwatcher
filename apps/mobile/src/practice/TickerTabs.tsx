import { ChartStore, type ChartMessage, type SelectedChart } from "@stockwatcher/chart-core";
import { Icon, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { runnersBySymbol } from "@stockwatcher/shared";
import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import Svg, { Path } from "react-native-svg";

import { usePressureBoard, useRocket } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { colors, fonts } from "../theme";
import { NO_TAB_VIEW, sameTabView, tabChange, tabLinePath, tabMark, tickerTabView, type TickerTabView } from "./tickerTabModel";

/** How often a tab looks at its candles. At a glance, not a ticker: nothing here is traded on. */
const EVERY_MS = 1000;
const LINE_H = 14;

/**
 * The practice panel's charts as tabs, each saying what its stock is doing (owner, 2026-12-28: the
 * bare tickers "aren't really telling me anything"): today's change, the last hour as a line, and
 * one mark when it is near a halt or running now. A tap puts it on the chart.
 *
 * The charts off screen are followed by their one-minute candles, on their own slot (`d0` to `d3`):
 * the server takes four charts a connection, which is what the panel holds, so a tab must never
 * open a fifth. The ones on screen are read from what the screen already has.
 */
export function TickerTabs({ symbols, selected, visible, feed, bin, store, onSelect }: { symbols: readonly string[]; selected: number; /** The charts on screen: they hold their own subscription. */ visible: readonly number[]; feed: MobileFeed; bin: number; store: SelectedChart; onSelect: (i: number) => void }) {
  const board = usePressureBoard(feed.pressure);
  const rocket = useRocket(feed.rocket);
  const runners = useMemo(() => runnersBySymbol(rocket), [rocket]);
  // By symbol, so a tab keeps its last picture while its chart moves on or off the screen.
  const [views, setViews] = useState<Readonly<Record<string, TickerTabView>>>({});
  const report = useCallback((symbol: string, view: TickerTabView) => {
    setViews((v) => (view === NO_TAB_VIEW || sameTabView(v[symbol], view) ? v : { ...v, [symbol]: view }));
  }, []);
  // The selected chart is always on screen; its candles are the screen's own.
  useEffect(() => {
    const read = () => {
      const d = store.get();
      if (d?.symbol) report(d.symbol, tickerTabView(d.series));
    };
    const id = setInterval(read, EVERY_MS);
    const off = store.subscribe(() => {
      // At once when another stock comes up, then once a second.
      const d = store.get();
      if (d?.symbol !== shown) {
        shown = d?.symbol;
        read();
      }
    });
    let shown = store.get()?.symbol;
    read();
    return () => {
      clearInterval(id);
      off();
    };
  }, [store, report]);
  return (
    <>
      {symbols.map((s, i) => (
        <TickerTab key={i} index={i} symbol={s} on={i === selected} view={views[s] ?? NO_TAB_VIEW} mark={s ? tabMark(s, board, runners.get(s)) : null} onSelect={onSelect} />
      ))}
      {symbols.map((s, i) => (s && !visible.includes(i) ? <TabFeed key={`${i}-${s}`} slot={`d${i}`} symbol={s} feed={feed} bin={bin} onView={report} /> : null))}
    </>
  );
}

/** One off-screen chart's candles. It draws nothing and never renders on a frame. */
function TabFeed({ slot, symbol, feed, bin, onView }: { slot: string; symbol: string; feed: MobileFeed; bin: number; onView: (symbol: string, view: TickerTabView) => void }) {
  useEffect(() => {
    const store = new ChartStore({ maxCandles: 1500 });
    const off = feed.subscribe({ id: slot, symbol, timeframe: "1m", profileBin: bin }, (m: ChartMessage) => {
      if (m.type === "chart.snapshot") {
        store.applySnapshot(m);
        read();
      } else if (m.type === "chart.update" || m.type === "chart.remove" || m.type === "chart.gap") store.applyIncrement(m);
    });
    const read = () => onView(symbol, tickerTabView(store.getSeries(symbol, "1m")));
    const id = setInterval(read, EVERY_MS);
    return () => {
      off();
      clearInterval(id);
      store.dispose();
    };
  }, [slot, symbol, feed, bin, onView]);
  return null;
}

const MARK_LABEL = { halt: ", near a halt", running: ", running" } as const;

const TickerTab = memo(function TickerTab({ index, symbol, on, view, mark, onSelect }: { index: number; symbol: string; on: boolean; view: TickerTabView; mark: "halt" | "running" | null; onSelect: (i: number) => void }) {
  useThemeVersion();
  const [width, setWidth] = useState(0);
  const change = tabChange(view.change);
  const down = change.startsWith("-");
  const tone = change === "" ? UI.textFaint : down ? UI.critical : UI.good;
  return (
    <Pressable
      accessibilityRole="tab"
      accessibilityState={{ selected: on }}
      accessibilityLabel={`Chart ${index + 1}: ${symbol}${change ? `, ${change} today` : ""}${mark ? MARK_LABEL[mark] : ""}`}
      onPress={() => onSelect(index)}
      style={({ pressed }) => [styles.tab, (on || pressed) && styles.tabOn]}
    >
      <Text numberOfLines={1} style={[styles.symbol, on && styles.symbolOn]}>{symbol || `Chart ${index + 1}`}</Text>
      <Text numberOfLines={1} style={[styles.change, { color: tone }]}>{change || " "}</Text>
      {/* The mark shares the line's row: beside the ticker it cut the name short on the cover screen. */}
      <View style={styles.foot}>
        <View style={styles.line} onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
          {width > 0 && (
            <Svg width={width} height={LINE_H} style={styles.svg}>
              <Path d={tabLinePath(view.line, width, LINE_H)} fill="none" stroke={tone} strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" opacity={on ? 1 : 0.7} />
            </Svg>
          )}
        </View>
        {mark && <Icon name={mark === "halt" ? "gauge" : "flame"} color={mark === "halt" ? UI.warning : colors.flame} size={14} />}
      </View>
    </Pressable>
  );
});

const styles = themed(() => StyleSheet.create({
  tab: { flex: 1, minWidth: 0, height: 60, borderRadius: 14, justifyContent: "center", paddingHorizontal: 9, backgroundColor: UI.panel },
  tabOn: { backgroundColor: UI.raised },
  symbol: { color: UI.textDim, fontFamily: fonts.semibold, fontSize: 12, lineHeight: 15 },
  symbolOn: { color: UI.text },
  change: { fontFamily: fonts.semibold, fontSize: 12, lineHeight: 15, fontVariant: ["tabular-nums"] },
  foot: { flexDirection: "row", alignItems: "center", gap: 4, height: LINE_H, marginTop: 2 },
  line: { flex: 1, minWidth: 0, height: LINE_H },
  // Out of the layout, so an old width never holds the row open when the mark arrives.
  svg: { position: "absolute", left: 0, top: 0 },
}));
