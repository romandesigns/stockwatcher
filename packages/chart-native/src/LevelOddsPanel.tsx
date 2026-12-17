import type { OddsCard } from "@stockwatcher/chart-core";
import { StyleSheet, Text, View, type StyleProp, type ViewStyle } from "react-native";
import Animated, { FadeIn, FadeOut, ReduceMotion } from "react-native-reanimated";
import { themed, useThemeVersion } from "./liveTheme.ts";
import { Icon, UI } from "./ui.tsx";

/**
 * A level's measured odds on the phone (chart-web LevelOddsCard's twin, the same chart-core
 * `oddsCard`), opened by tapping the level's tag and closed by tapping anywhere else: two bars
 * (this level, a random line), the exact figures in one line, and the caveat that they are
 * history, not a forecast. Raised surface, no border, no accent.
 */
export function LevelOddsPanel({ card, style }: { card: OddsCard; style?: StyleProp<ViewStyle> }) {
  useThemeVersion();
  return (
    <Animated.View
      pointerEvents="none"
      entering={FadeIn.duration(150).reduceMotion(ReduceMotion.System)}
      exiting={FadeOut.duration(120).reduceMotion(ReduceMotion.System)}
      style={[s.panel, style]}
      accessibilityRole="text"
      accessibilityLabel={`${card.title} ${card.price}. ${card.line}. ${card.note}`}
    >
      <View style={s.head}>
        {card.glyph && <Icon def={card.glyph} color={card.title.startsWith("LULD") ? UI.warning : UI.text} size={14} />}
        <Text style={s.title} numberOfLines={1}>
          {card.title}
        </Text>
        <Text style={s.price}>{card.price}</Text>
      </View>
      {card.bars.map((b, i) => (
        <View key={b.label} style={s.bar}>
          <Text style={[s.barLabel, i === 0 && { color: UI.text }]}>{b.label}</Text>
          <View style={s.track}>
            <View style={[s.fill, { width: `${Math.max(2, Math.min(100, b.pct))}%`, backgroundColor: i === 0 ? UI.text : UI.textDim, opacity: i === 0 ? 0.8 : 0.45 }]} />
          </View>
          <Text style={s.pct}>{`${Math.round(b.pct)}%`}</Text>
        </View>
      ))}
      <Text style={s.line}>{card.line}</Text>
      <Text style={s.note}>{card.note}</Text>
    </Animated.View>
  );
}

const s = themed(() =>
  StyleSheet.create({
    panel: { backgroundColor: UI.panel, borderRadius: 12, padding: 10, gap: 6, width: 236 },
    head: { flexDirection: "row", alignItems: "center", gap: 6 },
    title: { flexShrink: 1, color: UI.text, fontSize: 12, fontWeight: "600" },
    price: { marginLeft: "auto", color: UI.textDim, fontSize: 11, fontVariant: ["tabular-nums"] },
    bar: { flexDirection: "row", alignItems: "center", gap: 6 },
    barLabel: { width: 92, color: UI.textDim, fontSize: 11 },
    track: { flex: 1, height: 6, borderRadius: 3, backgroundColor: UI.row, overflow: "hidden" },
    fill: { height: 6, borderRadius: 3 },
    pct: { width: 34, textAlign: "right", color: UI.textDim, fontSize: 11, fontVariant: ["tabular-nums"] },
    line: { color: UI.textDim, fontSize: 11, lineHeight: 15 },
    note: { color: UI.textFaint, fontSize: 10, lineHeight: 13 },
  }),
);
