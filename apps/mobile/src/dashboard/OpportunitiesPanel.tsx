import { themed, Icon, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { opportunityItemCount, opportunityRecord, opportunitySections, opportunityToday, type OpportunitiesChannel, type OpportunityAlert, type OpportunityRowView } from "@stockwatcher/shared";
import { memo, useCallback, useState, useSyncExternalStore } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import { Collapse } from "../motion/Collapse";
import { useEvidence } from "../opportunity/useEvidence";
import { colors, fonts } from "../theme";
import { useTickerPress } from "../ui/useTickerPress";

/** From this list width two rows sit side by side (the Fold unfolded, tablets). */
const TWO_UP = 600;
const ROW_GAP = 6;

/**
 * Opportunities on the phone (the web's apps/web/src/dashboard/OpportunitiesPanel.tsx; server
 * crates/server/src/opportunity): stocks that can be traded cheaply enough, what to wait for, and
 * how the pretend trades went. Quiet: no banner, sound or haptic. The record after costs is always
 * above the rows. Hidden while empty. A tap opens the chart; the button opens the practice trade.
 */
export function OpportunitiesPanel({ channel, onPick, onPlan, reducedMotion, gap = 0 }: { channel: OpportunitiesChannel; onPick: (symbol: string) => void; onPlan: (a: OpportunityAlert) => void; reducedMotion: boolean; gap?: number }) {
  useThemeVersion();
  const subscribe = useCallback((cb: () => void) => channel.subscribe(cb), [channel]);
  const state = useSyncExternalStore(subscribe, useCallback(() => channel.get(), [channel]));
  const evidence = useEvidence();
  const [width, setWidth] = useState(0);
  const m = state.snapshot;
  const record = m && opportunityRecord(m, evidence?.["dip-1"]);
  const today = m && opportunityToday(m);
  const tone = record?.verdict === "proven" ? [UI.good, colors.goodBg] : record?.verdict === "losing" ? [UI.critical, colors.criticalBg] : [UI.textDim, UI.row];
  return (
    <Collapse open={opportunityItemCount(state) > 0} reducedMotion={reducedMotion} gap={gap}>
      <View style={styles.card} accessibilityLabel="Opportunities">
        <View style={styles.head}>
          <Icon name="trade" color={UI.textDim} size={14} />
          <Text accessibilityRole="header" style={styles.title} numberOfLines={1}>
            Opportunities
          </Text>
          {record && <Text style={[styles.verdict, { color: tone[0], backgroundColor: tone[1] }]}>{record.label}</Text>}
        </View>
        {record && <Text style={styles.foot}>{record.text}</Text>}
        {m && !state.connected && (
          <Text accessibilityRole="alert" style={styles.stale}>
            Reconnecting · last known state
          </Text>
        )}
        <View style={[styles.sections, !state.connected && styles.dimmed]} onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
          {m &&
            opportunitySections(m).map((s) => {
              const two = width >= TWO_UP && s.rows.length > 1;
              return (
                <View key={s.id} style={styles.section}>
                  <View style={styles.sectionHead}>
                    <Text style={styles.sectionTitle}>{s.title}</Text>
                    {s.id === "tests" && today && (
                      <Text style={styles.today} numberOfLines={1}>
                        {today}
                      </Text>
                    )}
                  </View>
                  <View style={styles.list}>
                    {s.rows.map((r, i) => (
                      // An odd last row on two columns takes the whole width (no orphan beside a gap).
                      <View key={r.key} style={{ width: two && !(i === s.rows.length - 1 && s.rows.length % 2 === 1) ? (width - ROW_GAP) / 2 : "100%" }}>
                        <Row row={r} onPick={onPick} onPlan={onPlan} />
                      </View>
                    ))}
                  </View>
                </View>
              );
            })}
        </View>
      </View>
    </Collapse>
  );
}

const Row = memo(
  function Row({ row: r, onPick, onPlan }: { row: OpportunityRowView; onPick: (s: string) => void; onPlan: (a: OpportunityAlert) => void }) {
    useThemeVersion();
    const press = useTickerPress(r.symbol, () => onPick(r.symbol));
    const lead = { accent: UI.accent, good: UI.good, critical: UI.critical, muted: UI.text }[r.tone];
    const alert = r.alert;
    return (
      <View style={styles.row}>
        <Pressable accessibilityRole="button" accessibilityLabel={r.aria} accessibilityHint="Opens its chart; tap, then press and hold to copy" {...press} style={({ pressed }) => [styles.main, pressed && { backgroundColor: UI.raised }]}>
          <View style={styles.line}>
            <Text style={styles.symbol}>{r.symbol}</Text>
            <Text style={[styles.lead, { color: lead }]} numberOfLines={1}>
              {r.lead}
            </Text>
          </View>
          <View style={styles.track}>
            <View style={[styles.fill, { width: `${r.bar * 100}%`, backgroundColor: r.tone === "muted" ? UI.textFaint : lead }]} />
          </View>
          <Text style={styles.detail} numberOfLines={1}>
            {r.detail}
          </Text>
        </Pressable>
        {alert ? (
          <Pressable accessibilityRole="button" accessibilityLabel={`${r.symbol}: record and trade plan`} onPress={() => onPlan(alert)} style={({ pressed }) => [styles.plan, pressed && { backgroundColor: UI.raised }]}>
            <Icon name="trade" color={UI.textDim} size={16} />
          </Pressable>
        ) : (
          <View style={styles.plan} />
        )}
      </View>
    );
  },
  (a, b) => a.onPick === b.onPick && a.onPlan === b.onPlan && a.row.aria === b.row.aria && a.row.bar === b.row.bar && a.row.tone === b.row.tone,
);

const styles = themed(() => StyleSheet.create({
  card: { borderRadius: 14, backgroundColor: UI.panel, paddingVertical: 10, paddingHorizontal: 8, gap: 6 },
  head: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 4, minHeight: 32 },
  title: { flexShrink: 1, color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  verdict: { marginLeft: "auto", borderRadius: 999, overflow: "hidden", paddingHorizontal: 8, paddingVertical: 2, fontSize: 11, fontFamily: fonts.semibold },
  foot: { color: UI.textFaint, fontSize: 11, lineHeight: 15, fontFamily: fonts.regular, paddingHorizontal: 4 },
  stale: { color: UI.warning, fontSize: 11, paddingHorizontal: 4 },
  dimmed: { opacity: 0.6 },
  sections: { gap: 12 },
  section: { gap: 6 },
  sectionHead: { flexDirection: "row", justifyContent: "space-between", alignItems: "baseline", gap: 8, paddingHorizontal: 4 },
  sectionTitle: { color: UI.textDim, fontSize: 11, fontFamily: fonts.semibold },
  today: { flexShrink: 1, color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  list: { flexDirection: "row", flexWrap: "wrap", gap: ROW_GAP },
  row: { flexDirection: "row", alignItems: "center", borderRadius: 10, backgroundColor: UI.row, overflow: "hidden" },
  main: { flex: 1, minWidth: 0, minHeight: 44, gap: 5, paddingVertical: 8, paddingLeft: 10, paddingRight: 4 },
  line: { flexDirection: "row", alignItems: "baseline", justifyContent: "space-between", gap: 8 },
  symbol: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  lead: { flexShrink: 1, fontSize: 13, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  track: { height: 4, borderRadius: 2, overflow: "hidden", backgroundColor: UI.raised },
  fill: { height: 4, borderRadius: 2 },
  detail: { color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  plan: { width: 44, minHeight: 44, alignSelf: "stretch", alignItems: "center", justifyContent: "center" },
}));
