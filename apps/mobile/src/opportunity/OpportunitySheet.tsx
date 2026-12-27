import { brokerOf, formatPrice, formatSize } from "@stockwatcher/chart-core";
import { AccountBadge, playHaptic, Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { accountBalance, lateNote, opportunityOrder, orderBlocked, planFor, planPrice, recordTitle, spreadView, tradeWarnings, TESTED_PLAN, type OpportunityAlert, type OpportunityPlan } from "@stockwatcher/shared";
import { useMemo, useRef, useSyncExternalStore } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

import { usePaperTrading, useQuoteSearch } from "../feed/hooks";
import type { MobileFeed } from "../feed/serverFeed";
import { SetupRecord } from "../insights/ScorecardView";
import { useReducedMotion } from "../motion/useReducedMotion";
import { colors, fonts } from "../theme";
import { showToast } from "../ui/toast";
import { useEvidence } from "./useEvidence";
import { useTradeCheck } from "./useTradeCheck";

// The opportunity card on the phone (the web's apps/web/src/opportunity/OpportunityCard.tsx): one
// alert as one sized practice trade, its record after costs first. Opened from a Runners row's
// press-and-hold sheet and from a logged notice, in the account of the feed it was opened from
// (live, or the replay on the practice screen). Rendered once at the app's root, as ValuesSheet is.

interface OpportunityState {
  open: boolean;
  target: { alert: OpportunityAlert; feed: MobileFeed } | null;
}
let state: OpportunityState = { open: false, target: null };
const listeners = new Set<() => void>();
const set = (next: OpportunityState) => {
  state = next;
  for (const l of listeners) l();
};
const subscribe = (fn: () => void) => {
  listeners.add(fn);
  return () => void listeners.delete(fn);
};

export function openOpportunity(alert: OpportunityAlert, feed: MobileFeed): void {
  set({ open: true, target: { alert, feed } });
}
// The target stays while the sheet slides out, so it does not empty on its way down.
const close = () => set({ ...state, open: false });

export function OpportunitySheet() {
  useThemeVersion();
  const { open, target } = useSyncExternalStore(subscribe, () => state);
  const reducedMotion = useReducedMotion();
  return (
    <Sheet open={open} onClose={close} title={target?.alert.symbol ?? ""} reducedMotion={reducedMotion}>
      {open && target && <Body key={`${target.alert.symbol}:${target.alert.kind}:${target.alert.at}`} alert={target.alert} feed={target.feed} />}
    </Sheet>
  );
}

function Body({ alert: fired, feed }: { alert: OpportunityAlert; feed: MobileFeed }) {
  useThemeVersion();
  const trading = usePaperTrading(feed);
  const account = trading.state;
  const check = useTradeCheck(fired.symbol, feed.source, fired.past);
  // The spread now, not the one it fired with, is what the order pays.
  const alert = useMemo(() => (check?.spreadBp == null ? fired : { ...fired, spreadBp: check.spreadBp }), [fired, check]);
  const query = useMemo(() => ({ filters: [], sort: "activity" as const, limit: 1, pins: [alert.symbol] }), [alert.symbol]);
  const quotes = useQuoteSearch(feed.quoteSearch, true, "opportunity", query);
  const last = quotes.rows.get(alert.symbol)?.price;
  const price = last !== undefined && last > 0 ? last : null;
  const evidence = useEvidence();
  const record = evidence?.[alert.kind];
  const at = price ?? (alert.past ? alert.price : null);
  const plan = useMemo(() => planFor(alert, at, account), [alert, at, account]);
  const blocked = orderBlocked(alert, price, account);
  const waits = price !== null && planPrice(alert, price) !== price;
  const warnings = tradeWarnings(check, plan?.qty ?? null);
  const late = alert.past ? null : lateNote(alert, quotes.t, price);
  // One press, one order: the button stays off while the sheet slides out.
  const sent = useRef(false);
  const place = () => {
    if (!plan || blocked || sent.current) return;
    sent.current = true;
    playHaptic("medium");
    trading.onPlace({ clientOrderId: `opp-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`, ...opportunityOrder(alert.symbol, plan, brokerOf(account) === "alpaca_paper", waits) });
    showToast(`Practice order sent: ${formatSize(plan.qty)} ${alert.symbol}`);
    close();
  };
  return (
    // Scrolls inside the sheet on a short screen (the Fold's cover in landscape).
    <ScrollView style={styles.scroll} contentContainerStyle={styles.body} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
      <Text style={styles.price}>{at === null ? "—" : `$${formatPrice(at)}`}</Text>
      <View style={styles.record}>
        <Text style={styles.dim}>{recordTitle(alert.kind)}</Text>
        {evidence === null ? <Text style={styles.faint}>Loading the record…</Text> : record ? <SetupRecord e={record} /> : <Text style={styles.faint}>No record yet for this alert, so nothing says it works.</Text>}
      </View>
      {late && <Text style={[styles.dim, { color: UI.warning }]}>{late}</Text>}
      {warnings.length > 0 && (
        <View style={styles.warnings} accessibilityLabel="Before you trade">
          {warnings.map((w) => (
            <Text key={w} style={[styles.dim, { color: UI.warning }]}>
              {w}
            </Text>
          ))}
        </View>
      )}
      {plan && account && <Plan plan={plan} balance={accountBalance(account.account)} spreadBp={alert.spreadBp} />}
      <Pressable accessibilityRole="button" accessibilityState={{ disabled: blocked !== null }} disabled={blocked !== null} onPress={place} style={({ pressed }) => [styles.action, styles.primary, blocked !== null && { opacity: 0.5 }, pressed && { opacity: 0.85 }]} testID="opportunity-place">
        <Text style={styles.primaryText}>Place practice order</Text>
      </Pressable>
      <View style={styles.foot}>
        <Text style={[styles.faint, styles.grow]} accessibilityLiveRegion="polite">
          {blocked ?? `Neither price in ${TESTED_PLAN.windowMin} minutes? The tested trade sells then; that part is yours.`}
        </Text>
        <AccountBadge state={account} />
      </View>
    </ScrollView>
  );
}

const money = (v: number) => `$${Math.abs(v).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;

/** Stop and target on one bar to scale, then what the trade costs. */
function Plan({ plan, balance, spreadBp }: { plan: OpportunityPlan; balance: number; spreadBp: number | null }) {
  useThemeVersion();
  const band = spreadView(spreadBp ?? undefined)?.band;
  return (
    <View style={styles.plan}>
      <View accessible accessibilityLabel={`Sell at $${formatPrice(plan.stop)} for a loss of ${money(plan.loss)}, or at $${formatPrice(plan.target)} for a gain of ${money(plan.gain)}`}>
        <View style={styles.ends}>
          <Text style={[styles.end, { color: UI.critical }]}>−{money(plan.loss)}</Text>
          <Text style={[styles.end, { color: UI.good }]}>+{money(plan.gain)}</Text>
        </View>
        <View style={styles.bar}>
          <View style={[styles.stop, { flex: TESTED_PLAN.stopPct }]} />
          <View style={[styles.target, { flex: TESTED_PLAN.targetPct }]} />
        </View>
        <View style={styles.ends}>
          <Text style={styles.faint}>Stop ${formatPrice(plan.stop)}</Text>
          <Text style={styles.faint}>Target ${formatPrice(plan.target)}</Text>
        </View>
      </View>
      <View style={styles.stats}>
        <Stat label="Shares" value={formatSize(plan.qty)} />
        <Stat label={`Of ${money(balance).replace(/\.00$/, "")}`} value={money(plan.spend)} />
        <Stat label="Spread cost" value={plan.spreadCost === null ? "Unknown" : money(plan.spreadCost)} color={band === "danger" ? UI.critical : band === "warning" ? UI.warning : undefined} />
      </View>
    </View>
  );
}

function Stat({ label, value, color }: { label: string; value: string; color?: string }) {
  useThemeVersion();
  return (
    <View style={styles.stat} accessible accessibilityLabel={`${label}: ${value}`}>
      <Text style={styles.faint} numberOfLines={1}>
        {label}
      </Text>
      <Text style={[styles.statValue, color !== undefined && { color }]} numberOfLines={1} adjustsFontSizeToFit>
        {value}
      </Text>
    </View>
  );
}

/** The button that opens the sheet from another one (a notice's read-out). */
export function PlanAction({ onPress }: { onPress: () => void }) {
  useThemeVersion();
  return (
    <Pressable accessibilityRole="button" accessibilityLabel="Record and trade plan" onPress={onPress} style={({ pressed }) => [styles.action, pressed && { backgroundColor: UI.raised }]}>
      <Text style={styles.actionText}>Trade plan</Text>
    </Pressable>
  );
}

const styles = themed(() =>
  StyleSheet.create({
    scroll: { flexGrow: 0, flexShrink: 1 },
    body: { gap: 14, paddingHorizontal: 4 },
    price: { color: UI.textDim, fontSize: 15, fontVariant: ["tabular-nums"], marginTop: -6 },
    record: { gap: 8, padding: 12, borderRadius: 12, backgroundColor: UI.row },
    warnings: { gap: 4, padding: 12, borderRadius: 12, backgroundColor: colors.warningBg },
    dim: { color: UI.textDim, fontFamily: fonts.regular, fontSize: 12, lineHeight: 17 },
    faint: { color: UI.textFaint, fontFamily: fonts.regular, fontSize: 12, lineHeight: 17, fontVariant: ["tabular-nums"] },
    grow: { flex: 1 },
    plan: { gap: 14 },
    ends: { flexDirection: "row", justifyContent: "space-between" },
    end: { fontFamily: fonts.semibold, fontSize: 15, fontVariant: ["tabular-nums"] },
    bar: { flexDirection: "row", gap: 2, height: 8, marginVertical: 6 },
    stop: { borderTopLeftRadius: 4, borderBottomLeftRadius: 4, backgroundColor: UI.critical },
    target: { borderTopRightRadius: 4, borderBottomRightRadius: 4, backgroundColor: UI.good },
    stats: { flexDirection: "row", gap: 8 },
    stat: { flex: 1, minWidth: 0, gap: 2 },
    statValue: { color: UI.text, fontFamily: fonts.semibold, fontSize: 14, fontVariant: ["tabular-nums"] },
    action: { minHeight: 48, borderRadius: 12, alignItems: "center", justifyContent: "center", backgroundColor: UI.row },
    actionText: { color: UI.text, fontFamily: fonts.regular, fontSize: 14 },
    primary: { backgroundColor: UI.accent },
    primaryText: { color: UI.accentFg, fontFamily: fonts.semibold, fontSize: 15 },
    foot: { flexDirection: "row", alignItems: "flex-start", gap: 12 },
  }),
);
