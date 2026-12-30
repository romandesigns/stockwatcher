import { money } from "@stockwatcher/app-state";
import { formatEtDate, formatEtTime, formatPrice, formatSize, type IconName, type PaperTrade } from "@stockwatcher/chart-core";
import { Icon, playHaptic, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { useState, type ReactNode } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View, type NativeScrollEvent, type NativeSyntheticEvent, type StyleProp, type ViewStyle } from "react-native";

import { fonts } from "../theme";

// The pieces the practice trades' card and its two sheets share.

/** A result's colour: gains green, losses red, nothing in the quiet tone. */
export const tone = (v: number) => (v > 0 ? UI.good : v < 0 ? UI.critical : UI.textDim);
export const count = (n: number) => `${n.toLocaleString("en-US")} trade${n === 1 ? "" : "s"}`;

/**
 * One of a few, each option as wide as its words need (chart-native's Segmented gives them all the
 * same width). `fill` stretches them over the row; only then may they grow, because on the phone
 * growing options make the track itself take all the room there is and push its neighbour off.
 * `surface` is the track: recessed as the sheets need it, or the panel colour on the page itself.
 */
export function Choice<T extends string>({ label, value, options, onPick, fill = false, surface = UI.bg }: { label: string; value: T; options: readonly (readonly [T, string])[]; onPick: (v: T) => void; fill?: boolean; surface?: string }) {
  useThemeVersion();
  return (
    <View accessibilityRole="radiogroup" accessibilityLabel={label} style={[s.track, { backgroundColor: surface }, !fill && { alignSelf: "flex-start" }]}>
      {options.map(([id, text]) => (
        <Pressable
          key={id}
          accessibilityRole="radio"
          accessibilityState={{ checked: id === value }}
          accessibilityLabel={text}
          onPress={() => {
            playHaptic("selection");
            onPick(id);
          }}
          // 38 + the track's 3 above and below: a 44 pt target.
          hitSlop={{ top: 3, bottom: 3 }}
          style={[s.option, fill ? s.fill : s.fit, id === value && { backgroundColor: UI.raised }]}
        >
          <Text numberOfLines={1} style={[s.optionText, id === value && { color: UI.text }]}>
            {text}
          </Text>
        </Pressable>
      ))}
    </View>
  );
}

export function IconTile({ name, color = UI.text, size = 40 }: { name: IconName; color?: string; size?: number }) {
  useThemeVersion();
  return (
    <View style={[s.tile, { width: size, height: size, borderRadius: size * 0.3 }]}>
      <Icon name={name} color={color} size={size / 2} />
    </View>
  );
}

export function SheetButton({ label, icon, onPress, primary, danger, disabled, style }: { label: string; icon?: IconName; onPress: () => void; primary?: boolean; danger?: boolean; disabled?: boolean; style?: StyleProp<ViewStyle> }) {
  useThemeVersion();
  const color = primary ? UI.accentFg : danger ? UI.critical : UI.text;
  return (
    <Pressable accessibilityRole="button" accessibilityState={{ disabled: !!disabled }} disabled={disabled} onPress={onPress} style={({ pressed }) => [s.button, primary && { backgroundColor: UI.accent }, (pressed || disabled) && { opacity: disabled ? 0.45 : 0.8 }, style]}>
      {icon && <Icon name={icon} color={color} size={16} />}
      <Text numberOfLines={1} style={[s.buttonText, { color }]}>
        {label}
      </Text>
    </Pressable>
  );
}

/** A trade in two lines: stock, side and shares over the time; the result over the prices. */
export function TradeLines({ trade: t }: { trade: PaperTrade }) {
  return (
    <>
      <View style={s.left}>
        <Text numberOfLines={1} style={s.quiet}>
          <Text style={s.symbol}>{t.symbol}</Text>
          {`  ${t.side === "buy" ? "Long" : "Short"} ${formatSize(t.qty)}`}
        </Text>
        <Text numberOfLines={1} style={s.faint}>{`${formatEtDate(t.closedAt)} ${formatEtTime(t.closedAt)}`}</Text>
      </View>
      <View style={s.right}>
        <Text style={[s.result, { color: tone(t.result) }]}>{money(t.result)}</Text>
        <Text style={s.quiet}>{`${formatPrice(t.entry)} → ${formatPrice(t.exit)}`}</Text>
      </View>
    </>
  );
}

const PAGE = 30;

/** Rows in a box of one height that scrolls. They are added a page at a time as it nears its end, so five hundred trades open as fast as thirty. */
export function Rows<T>({ items, height, label, render }: { items: readonly T[]; height: number; label: string; render: (item: T) => ReactNode }) {
  const [shown, setShown] = useState(PAGE);
  const more = ({ nativeEvent: e }: NativeSyntheticEvent<NativeScrollEvent>) => {
    if (shown < items.length && e.contentOffset.y + e.layoutMeasurement.height > e.contentSize.height - height) setShown(shown + PAGE);
  };
  return (
    <ScrollView nestedScrollEnabled showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} accessibilityLabel={label} onScroll={more} scrollEventThrottle={32} style={{ height, flexGrow: 0, borderRadius: 10 }} contentContainerStyle={{ gap: 4 }}>
      {items.slice(0, shown).map(render)}
    </ScrollView>
  );
}

const s = themed(() => StyleSheet.create({
  track: { flexDirection: "row", borderRadius: 12, padding: 3, gap: 2 },
  fill: { flexGrow: 1, paddingHorizontal: 7 },
  fit: { paddingHorizontal: 12 },
  option: { height: 38, borderRadius: 9, alignItems: "center", justifyContent: "center" },
  optionText: { color: UI.textDim, fontSize: 13, fontFamily: fonts.semibold },
  tile: { flexShrink: 0, alignItems: "center", justifyContent: "center", backgroundColor: UI.raised },
  button: { flexGrow: 1, flexBasis: 0, minHeight: 48, flexDirection: "row", gap: 8, paddingHorizontal: 10, borderRadius: 12, alignItems: "center", justifyContent: "center", backgroundColor: UI.row },
  buttonText: { fontSize: 15, fontFamily: fonts.semibold },
  left: { flex: 1, minWidth: 0, gap: 1 },
  right: { alignItems: "flex-end", gap: 1 },
  symbol: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  result: { fontSize: 14, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  quiet: { color: UI.textDim, fontSize: 12, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  faint: { color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
}));
