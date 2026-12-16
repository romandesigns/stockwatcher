import type { IconName } from "@stockwatcher/chart-core";
import { Icon, playHaptic, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { filterHelp, HELP_ITEMS, HELP_SECTIONS, helpItemsIn, type HelpItem, type HelpTone } from "@stockwatcher/shared";
import { useNavigation } from "@react-navigation/native";
import { memo, useDeferredValue, useMemo, useRef, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, TextInput, View, type LayoutChangeEvent, type ScrollViewInstance } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { useReducedMotion } from "../motion/useReducedMotion";
import { colors, fonts, keyboardAppearance } from "../theme";
import { HelpVisual } from "./HelpVisual";

// Help on the phone (owner, 2026-12-07): the same registry as the web's #/help (packages/shared
// help.ts), every item drawn by the app's own renderer (HelpVisual). Pushed over the tabs from
// Settings → Help with the shared push (iOS edge swipe and Android back through the same spec).
// A search filters as you type; the section index jumps the list. One column on a phone and the
// Fold's cover screen, two from 600 dp (unfolded), measured with onLayout.

const TWO_COLUMNS_DP = 600;

const toneColor = (t: HelpTone | undefined): string => (t === "good" ? colors.good : t === "warning" ? colors.warning : t === "danger" ? colors.critical : t === "accent" ? colors.accent : colors.textDim);

export function HelpScreen() {
  useThemeVersion();
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  const reducedMotion = useReducedMotion();
  const [query, setQuery] = useState("");
  const q = useDeferredValue(query);
  const [width, setWidth] = useState(0);
  const shown = useMemo(() => filterHelp(HELP_ITEMS, q), [q]);
  const scroll = useRef<ScrollViewInstance>(null);
  const sectionY = useRef(new Map<string, number>());
  const two = width >= TWO_COLUMNS_DP;
  const sections = HELP_SECTIONS.map((s) => ({ s, items: helpItemsIn(shown, s.id) })).filter((x) => x.items.length > 0);

  const jump = (id: string) => {
    const y = sectionY.current.get(id);
    if (y === undefined) return;
    playHaptic("selection");
    scroll.current?.scrollTo({ y: Math.max(0, y - 8), animated: !reducedMotion });
  };

  return (
    <View style={[s.screen, { paddingTop: insets.top + 4 }]} onLayout={(e: LayoutChangeEvent) => setWidth(e.nativeEvent.layout.width)}>
      <View style={s.top}>
        <Pressable accessibilityRole="button" accessibilityLabel="Back" onPress={() => navigation.goBack()} style={({ pressed }) => [s.square, pressed && { backgroundColor: UI.raised }]}>
          <Icon name="chevronLeft" color={colors.textDim} size={18} />
        </Pressable>
        <Text style={s.title} accessibilityRole="header">
          Help
        </Text>
        <Text style={s.count}>
          {HELP_ITEMS.length} items · {HELP_SECTIONS.length} sections
        </Text>
      </View>
      <View style={s.searchRow}>
        <Icon name="search" color={colors.textFaint} size={15} />
        <TextInput keyboardAppearance={keyboardAppearance()}
          value={query}
          onChangeText={setQuery}
          placeholder="Search icons, colours, words…"
          placeholderTextColor={colors.textFaint}
          autoCorrect={false}
          autoCapitalize="none"
          spellCheck={false}
          returnKeyType="search"
          accessibilityLabel="Search help"
          style={s.input}
        />
        {query.length > 0 && (
          <Pressable accessibilityRole="button" accessibilityLabel="Clear search" hitSlop={10} onPress={() => setQuery("")} style={s.clear}>
            <Icon name="clear" color={colors.textDim} size={16} />
          </Pressable>
        )}
      </View>
      <ScrollView ref={scroll} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" contentContainerStyle={{ gap: 18, paddingBottom: insets.bottom + 24, paddingTop: 8 }}>
        <View style={s.index} accessibilityLabel="Jump to section">
          {HELP_SECTIONS.map((sec) => {
            const n = helpItemsIn(shown, sec.id).length;
            return (
              <Pressable
                key={sec.id}
                accessibilityRole="button"
                accessibilityLabel={`${sec.title}, ${n} items`}
                disabled={n === 0}
                onPress={() => jump(sec.id)}
                style={({ pressed }) => [s.indexItem, two && s.indexItemWide, pressed && { backgroundColor: UI.raised }, n === 0 && { opacity: 0.4 }]}
              >
                <Icon name={sec.icon as IconName} color={colors.textDim} size={14} />
                <Text style={s.indexText} numberOfLines={2}>
                  {sec.title}
                </Text>
                <Text style={s.indexCount}>{n}</Text>
              </Pressable>
            );
          })}
        </View>
        {sections.length === 0 && <Text style={s.empty}>Nothing matches “{q}”. Try a colour, a shape or a panel name.</Text>}
        {sections.map(({ s: sec, items }) => (
          <View key={sec.id} style={{ gap: 12 }} onLayout={(e: LayoutChangeEvent) => sectionY.current.set(sec.id, e.nativeEvent.layout.y)}>
            <View style={{ gap: 2 }}>
              <View style={s.sectionHead}>
                <Icon name={sec.icon as IconName} color={colors.textDim} size={16} />
                <Text style={s.sectionTitle} accessibilityRole="header">
                  {sec.title}
                </Text>
              </View>
              <Text style={s.blurb}>{sec.blurb}</Text>
            </View>
            <View style={s.grid}>
              {items.map((i) => (
                <View key={i.id} style={two ? s.cellHalf : s.cell}>
                  <HelpItemView item={i} reducedMotion={reducedMotion} />
                </View>
              ))}
            </View>
          </View>
        ))}
      </ScrollView>
    </View>
  );
}

const HelpItemView = memo(function HelpItemView({ item: i, reducedMotion }: { item: HelpItem; reducedMotion: boolean }) {
  return (
    <View style={s.item} accessible={false}>
      {/* The sample tile: a fill, because it is a stage for the live item (light layouts). */}
      <View style={s.tile}>
        <HelpVisual v={i.visual} reducedMotion={reducedMotion} />
      </View>
      <View style={s.body}>
        <Text style={s.name} accessibilityRole="header">
          {i.name}
        </Text>
        <Text style={s.meaning}>{i.meaning}</Text>
        {i.states?.map((st, k) => (
          <View key={k} style={s.state}>
            <View style={s.stateKey}>{st.visual ? <HelpVisual v={st.visual} small reducedMotion={reducedMotion} /> : <View style={[s.dot, { backgroundColor: toneColor(st.tone) }]} />}</View>
            <Text style={s.stateText}>
              <Text style={s.stateName}>{st.name}</Text> · {st.meaning}
            </Text>
          </View>
        ))}
        <Text style={s.meta}>
          <Text style={s.metaKey}>Where </Text>
          {i.where}
        </Text>
        <Text style={s.meta}>
          <Text style={s.metaKey}>Tap / hold </Text>
          {i.action}
        </Text>
      </View>
    </View>
  );
});

const s = themed(() =>
  StyleSheet.create({
    screen: { flex: 1, backgroundColor: colors.bg, paddingHorizontal: 12 },
    top: { flexDirection: "row", alignItems: "center", gap: 8, minHeight: 44 },
    square: { width: 44, height: 44, marginLeft: -8, borderRadius: 10, alignItems: "center", justifyContent: "center" },
    title: { color: colors.text, fontFamily: fonts.semibold, fontSize: 17 },
    count: { color: colors.textDim, fontFamily: fonts.regular, fontSize: 12, marginLeft: "auto" },
    searchRow: { flexDirection: "row", alignItems: "center", gap: 8, minHeight: 44, marginTop: 6, paddingHorizontal: 12, borderRadius: 10, backgroundColor: colors.bgRow },
    input: { flex: 1, color: colors.text, fontFamily: fonts.regular, fontSize: 16, paddingVertical: 8 },
    clear: { width: 32, height: 32, alignItems: "center", justifyContent: "center" },
    index: { flexDirection: "row", flexWrap: "wrap", gap: 6 },
    indexItem: { flexBasis: "48%", flexGrow: 1, flexDirection: "row", alignItems: "center", gap: 8, minHeight: 44, paddingHorizontal: 10, paddingVertical: 6, borderRadius: 10, backgroundColor: colors.bgPanel },
    indexItemWide: { flexBasis: "23%" },
    indexText: { flex: 1, color: colors.textDim, fontFamily: fonts.semibold, fontSize: 12, lineHeight: 15 },
    indexCount: { color: colors.textFaint, fontFamily: fonts.regular, fontSize: 10, fontVariant: ["tabular-nums"] },
    empty: { color: colors.textDim, fontFamily: fonts.regular, fontSize: 14, textAlign: "center", paddingVertical: 24 },
    sectionHead: { flexDirection: "row", alignItems: "center", gap: 8 },
    sectionTitle: { color: colors.text, fontFamily: fonts.semibold, fontSize: 15 },
    blurb: { color: colors.textDim, fontFamily: fonts.regular, fontSize: 12, lineHeight: 16 },
    grid: { flexDirection: "row", flexWrap: "wrap", columnGap: 24, rowGap: 20 },
    cell: { width: "100%" },
    cellHalf: { width: "48%", flexGrow: 1 },
    item: { flexDirection: "row", flexWrap: "wrap", alignItems: "flex-start", gap: 12 },
    tile: { minWidth: 96, minHeight: 48, paddingHorizontal: 10, paddingVertical: 8, borderRadius: 10, backgroundColor: colors.bgPanel, alignItems: "center", justifyContent: "center" },
    body: { flex: 1, flexBasis: 200, gap: 6 },
    name: { color: colors.text, fontFamily: fonts.semibold, fontSize: 14 },
    meaning: { color: colors.textDim, fontFamily: fonts.regular, fontSize: 13, lineHeight: 18 },
    state: { flexDirection: "row", alignItems: "center", gap: 8 },
    stateKey: { minWidth: 60, flexShrink: 0, minHeight: 24, alignItems: "center", justifyContent: "center" },
    dot: { width: 6, height: 6, borderRadius: 3 },
    stateText: { flex: 1, color: colors.textDim, fontFamily: fonts.regular, fontSize: 12, lineHeight: 16 },
    stateName: { color: colors.text, fontFamily: fonts.semibold },
    meta: { color: colors.textDim, fontFamily: fonts.regular, fontSize: 12, lineHeight: 16 },
    metaKey: { color: colors.textFaint },
  }),
);
