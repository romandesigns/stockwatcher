import { Icon, playHaptic, Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import type { ValueLine } from "@stockwatcher/shared";
import { useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

import { useReducedMotion } from "../motion/useReducedMotion";
import { fonts } from "../theme";
import { copyTicker } from "../ui/useTickerPress";
import { GlyphSvg, inkOf } from "./Glyph";
import { usePalette } from "../themeStore";

// The row's exact values on the phone (owner, 2026-12-06, "visual, not numeric", decision 3): a
// tap on a panel row still loads the chart; press-and-hold opens this sheet with every value the
// row's glyphs stand for (packages/shared rowGlyphs.ts, the same lines the web's values card
// lists), with Copy ticker inside it (the old tap-then-hold copy moved here) and one accent Open
// chart. Rendered once at the app's root (App.tsx), opened through `openValues`, as AlertSheet is.

export interface ValuesSheetState {
  open: boolean;
  symbol: string;
  title?: string;
  lines: readonly ValueLine[];
  onOpen: (() => void) | null;
  /** An alert row's record and trade plan; absent on rows that are not alerts. */
  onPlan?: (() => void) | null;
}

let state: ValuesSheetState = { open: false, symbol: "", lines: [], onOpen: null };
const listeners = new Set<() => void>();

export const valuesSheet = {
  get: (): ValuesSheetState => state,
  subscribe(fn: () => void) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },
  set(next: Partial<ValuesSheetState>) {
    state = { ...state, ...next };
    for (const l of listeners) l();
  },
};

/** Opens the values sheet for a row. */
export function openValues(symbol: string, lines: readonly ValueLine[], onOpen: () => void, title?: string, onPlan?: () => void): void {
  playHaptic("light");
  valuesSheet.set({ open: true, symbol, lines, onOpen, title, onPlan: onPlan ?? null });
}

/**
 * A panel row's Pressable handlers: a tap loads the chart at once (no double-tap wait any more:
 * the copy gesture moved into the sheet), a 450 ms press-and-hold opens the values sheet. A press
 * the list takes away (scrolling) fires neither: Pressable's own rule.
 */
export function useRowPress(symbol: string, onTap: () => void, lines: readonly ValueLine[], title?: string, onPlan?: () => void) {
  const latest = useRef({ symbol, onTap, lines, title, onPlan });
  useLayoutEffect(() => {
    latest.current = { symbol, onTap, lines, title, onPlan };
  });
  return {
    onPress: () => latest.current.onTap(),
    onLongPress: () => {
      const l = latest.current;
      openValues(l.symbol, l.lines, l.onTap, l.title, l.onPlan);
    },
    delayLongPress: 450,
  };
}

/** The values list: glyph (or icon) key, value strong, label dim. */
export function ValueList({ lines }: { lines: readonly ValueLine[] }) {
  useThemeVersion();
  const palette = usePalette();
  return (
    <View style={styles.list} testID="values-list">
      {lines.map((l, i) => (
        <View key={i} style={styles.line} accessible accessibilityLabel={`${l.label}: ${l.value}`}>
          <View style={styles.key}>
            {l.icon && <Icon name={l.icon.name as "flame"} color={inkOf(l.icon.ink, palette, palette.textDim) ?? palette.textDim} size={14} />}
            {l.glyph && <GlyphSvg g={l.glyph} />}
          </View>
          <View style={styles.text}>
            <Text style={styles.value} numberOfLines={1}>
              {l.value}
            </Text>
            <Text style={styles.label}>{l.label}</Text>
          </View>
        </View>
      ))}
    </View>
  );
}

/** The sheet itself: render once at the app's root. */
export function ValuesSheet() {
  useThemeVersion();
  const s = useSyncExternalStore(valuesSheet.subscribe, valuesSheet.get);
  const reducedMotion = useReducedMotion();
  const close = () => valuesSheet.set({ open: false });
  return (
    <Sheet open={s.open} onClose={close} title={s.symbol} badge={s.title ? <Text style={styles.subtitle} numberOfLines={1}>{s.title}</Text> : undefined} reducedMotion={reducedMotion}>
      <ScrollView style={styles.scroll} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
        <ValueList lines={s.lines} />
      </ScrollView>
      <View style={styles.actions}>
        <Pressable
          accessibilityRole="button"
          onPress={() => {
            copyTicker(s.symbol);
            close();
          }}
          style={({ pressed }) => [styles.action, pressed && styles.pressed]}
          testID="values-copy"
        >
          <Text style={styles.actionText}>Copy ticker</Text>
        </Pressable>
        {s.onPlan && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Record and trade plan"
            onPress={() => {
              const plan = s.onPlan;
              close();
              plan?.();
            }}
            style={({ pressed }) => [styles.action, pressed && styles.pressed]}
            testID="values-plan"
          >
            <Text style={styles.actionText}>Trade plan</Text>
          </Pressable>
        )}
        <Pressable
          accessibilityRole="button"
          onPress={() => {
            const open = s.onOpen;
            close();
            open?.();
          }}
          style={({ pressed }) => [styles.action, styles.primary, pressed && styles.pressed]}
          testID="values-open"
        >
          <Text style={[styles.actionText, styles.primaryText]}>Open chart</Text>
        </Pressable>
      </View>
    </Sheet>
  );
}

const styles = themed(() =>
  StyleSheet.create({
    scroll: { maxHeight: 420 },
    list: { gap: 2, paddingHorizontal: 4 },
    line: { flexDirection: "row", alignItems: "center", gap: 10, paddingVertical: 5, minHeight: 36 },
    key: { width: 60, flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 4 },
    text: { flex: 1, minWidth: 0 },
    value: { color: UI.text, fontFamily: fonts.semibold, fontSize: 13, fontVariant: ["tabular-nums"] },
    label: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 11.5, lineHeight: 15 },
    subtitle: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 12, flexShrink: 1, marginLeft: 8 },
    actions: { flexDirection: "row", gap: 8, marginTop: 12, paddingHorizontal: 4 },
    action: { flex: 1, minHeight: 44, borderRadius: 10, alignItems: "center", justifyContent: "center", backgroundColor: UI.row },
    primary: { backgroundColor: UI.accent },
    pressed: { opacity: 0.85 },
    actionText: { color: UI.text, fontFamily: fonts.regular, fontSize: 14 },
    primaryText: { color: UI.accentFg, fontFamily: fonts.semibold },
  }),
);
