import { Icon, playHaptic, Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { aiFact, aiPct, aiPrice, aiSignedPct, type AiChannel, type AiPickWire } from "@stockwatcher/shared";
import { useSyncExternalStore } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

import { openTickerChart } from "../navigation/ref";
import { appActions, useApp } from "../state/store";
import { fonts } from "../theme";
import { aiFindPick } from "./aiView";
import { chgColor, OddsBar, ReasonGlyph, useAi } from "./parts";

// One pick's tap sheet (design phone-sheet-dark.png): odds, the reasons in words, the exact values
// behind them, how often that odds range came true, then Open chart (the sheet's one accent
// button) and Watch (the synced favorites). Opened from the dashboard card and the full view
// through `openAiPick`; rendered once by the dashboard, which owns the live AI channel.

let tapped: AiPickWire | null = null;
const listeners = new Set<() => void>();
const sheetStore = {
  get: () => tapped,
  subscribe(fn: () => void) {
    listeners.add(fn);
    return () => {
      listeners.delete(fn);
    };
  },
};
function setTapped(p: AiPickWire | null) {
  tapped = p;
  for (const l of listeners) l();
}

/** Opens the sheet on a pick. */
export function openAiPick(p: AiPickWire): void {
  playHaptic("light");
  setTapped(p);
}

export function AiPickSheet({ channel, reducedMotion }: { channel: AiChannel; reducedMotion: boolean }) {
  useThemeVersion();
  const held = useSyncExternalStore(sheetStore.subscribe, sheetStore.get);
  const state = useAi(channel);
  // The newest frame's copy, so odds and facts stay live while the sheet is open.
  const p = aiFindPick(state.panel, held);
  const watching = useApp((s) => (p ? s.favorites.includes(p.symbol) : false));
  const close = () => setTapped(null);
  return (
    <Sheet
      open={!!held}
      onClose={close}
      title={p?.symbol ?? ""}
      reducedMotion={reducedMotion}
      badge={
        p ? (
          <Text style={styles.head} numberOfLines={1}>
            <Text style={styles.price}>{aiPrice(p.last)}</Text>
            {"  "}
            <Text style={{ color: chgColor(p.chg) }}>{aiSignedPct(p.chg)}</Text>
          </Text>
        ) : undefined
      }
    >
      {p && (
        <ScrollView style={styles.scroll} contentContainerStyle={styles.body} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
          <View style={styles.oddsLine} accessible accessibilityLabel={`Odds ${aiPct(p.prob)} of +10% before −5% within 30 minutes`}>
            <Text style={styles.odds}>{aiPct(p.prob)}</Text>
            <OddsBar prob={p.prob} top height={8} style={{ flex: 1 }} />
          </View>
          <Text style={styles.rule}>odds of +10% before −5% within 30 min</Text>
          {p.reasons.length > 0 && (
            <View style={styles.reasons}>
              {p.reasons.map((r) => (
                <View key={r.id} style={styles.reason}>
                  <View style={styles.reasonTile}>
                    <ReasonGlyph id={r.id} />
                  </View>
                  <Text style={styles.reasonText}>{r.label}</Text>
                </View>
              ))}
            </View>
          )}
          {p.facts.length > 0 && (
            <View style={styles.facts}>
              {p.facts.map((f) => (
                <View key={f.id} style={styles.fact} accessible accessibilityLabel={`${f.label}: ${aiFact(f)}`}>
                  <Text style={styles.factLabel}>{f.label}</Text>
                  <Text style={styles.factValue}>{aiFact(f)}</Text>
                </View>
              ))}
            </View>
          )}
          {!!p.calib_note && <Text style={styles.note}>{p.calib_note}</Text>}
        </ScrollView>
      )}
      {p && (
        <View style={styles.actions}>
          <Pressable
            accessibilityRole="button"
            onPress={() => {
              const sym = p.symbol;
              close();
              openTickerChart(sym);
            }}
            style={({ pressed }) => [styles.action, styles.primary, pressed && styles.pressed]}
          >
            <Text style={[styles.actionText, styles.primaryText]}>Open chart</Text>
          </Pressable>
          <Pressable
            accessibilityRole="button"
            accessibilityState={{ selected: watching }}
            accessibilityLabel={watching ? `Stop watching ${p.symbol}` : `Watch ${p.symbol}`}
            onPress={() => appActions().toggleFavorite(p.symbol)}
            style={({ pressed }) => [styles.action, pressed && styles.pressed]}
          >
            <Icon name={watching ? "starOn" : "star"} color={UI.textDim} size={15} />
            <Text style={styles.actionText}>{watching ? `Watching ${p.symbol}` : `Watch ${p.symbol}`}</Text>
          </Pressable>
        </View>
      )}
    </Sheet>
  );
}

const styles = themed(() =>
  StyleSheet.create({
    head: { marginLeft: 10, flexShrink: 1, fontFamily: fonts.semibold, fontSize: 15, fontVariant: ["tabular-nums"] },
    price: { color: UI.text },
    scroll: { maxHeight: 460 },
    body: { gap: 12, paddingHorizontal: 4, paddingBottom: 4 },
    oddsLine: { flexDirection: "row", alignItems: "center", gap: 12 },
    odds: { color: UI.text, fontFamily: fonts.semibold, fontSize: 34, fontVariant: ["tabular-nums"] },
    rule: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 13, marginTop: -6 },
    reasons: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
    reason: { flexDirection: "row", alignItems: "center", gap: 8, minHeight: 40, paddingLeft: 6, paddingRight: 12, borderRadius: 10, backgroundColor: UI.row },
    reasonTile: { width: 26, height: 26, borderRadius: 7, alignItems: "center", justifyContent: "center", backgroundColor: UI.raised },
    reasonText: { color: UI.text, fontFamily: fonts.regular, fontSize: 13 },
    facts: { gap: 2 },
    fact: { flexDirection: "row", alignItems: "center", minHeight: 36, gap: 12 },
    factLabel: { flex: 1, color: UI.textDim, fontFamily: fonts.regular, fontSize: 14 },
    factValue: { color: UI.text, fontFamily: fonts.semibold, fontSize: 14, fontVariant: ["tabular-nums"] },
    note: { color: UI.textFaint, fontFamily: fonts.regular, fontSize: 12, lineHeight: 17 },
    actions: { gap: 8, marginTop: 14, paddingHorizontal: 4 },
    action: { flexDirection: "row", gap: 8, minHeight: 48, borderRadius: 12, alignItems: "center", justifyContent: "center", backgroundColor: UI.row },
    primary: { backgroundColor: UI.accent },
    pressed: { opacity: 0.85 },
    actionText: { color: UI.text, fontFamily: fonts.semibold, fontSize: 15 },
    primaryText: { color: UI.accentFg },
  }),
);
