import { money, PRACTICE_STEPS, practiceMoney, practiceOutcome, readStartingCash, SIM_CASH, stepped, tradesCsv, type PracticeStep, type PracticeTrading } from "@stockwatcher/app-state";
import type { IconName, PaperState, PaperTrade } from "@stockwatcher/chart-core";
import { playHaptic, Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { useCallback, useState, useSyncExternalStore, type ReactNode } from "react";
import { Pressable, ScrollView, Share, StyleSheet, Text, TextInput, View } from "react-native";
import Svg, { Circle, Path } from "react-native-svg";

import type { MobileFeed } from "../feed/serverFeed";
import { appActions, useApp } from "../state/store";
import { colors, fonts } from "../theme";
import { SwitchTrack } from "../ui/SwitchTrack";
import { showToast } from "../ui/toast";
import { Choice, IconTile, SheetButton } from "./parts";

const dollars = (v: number) => `$${v.toLocaleString("en-US")}`;
const SIZES = [
  ["risk", "Risk"],
  ["shares", "Shares"],
] as const;
/** The picture beside target and stop is drawn this tall; the two halves are half of it each. */
const TRADE_H = 136;

/**
 * The Trades options on the phone (the web's PracticeAccountOptions, owner 2026-12-27): the practice
 * account's size, what each new trade starts from, and the past trades' export and reset. Every
 * control saves at once and on every device (synced `practiceTrading`), except the account size,
 * which starts the account over and so has its own button.
 */
export function TradeOptionsSheet({ open, onClose, feed, trades, reducedMotion }: { open: boolean; onClose: () => void; feed: MobileFeed; trades: readonly PaperTrade[]; reducedMotion: boolean }) {
  return (
    <Sheet open={open} onClose={onClose} title="Trades options" reducedMotion={reducedMotion}>
      <ScrollView keyboardShouldPersistTaps="handled" showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} style={s.scroll} contentContainerStyle={s.body}>
        {open && <Options feed={feed} trades={trades} onDone={onClose} />}
      </ScrollView>
    </Sheet>
  );
}

function Options({ feed, trades, onDone }: { feed: MobileFeed; trades: readonly PaperTrade[]; onDone: () => void }) {
  useThemeVersion();
  const t = useApp((x) => x.practiceTrading);
  const cash = useApp((x) => x.simulatorCash);
  const state = useSyncExternalStore(useCallback((cb: () => void) => feed.onPaper(cb), [feed]), useCallback(() => feed.paperLatest(), [feed]));
  const set = (change: Partial<PracticeTrading>) => appActions().setPracticeTrading(change);
  const step = (key: PracticeStep, label: string, text: string) => (
    <Stepper label={label} value={text} first={t[key] <= PRACTICE_STEPS[key][0]} last={t[key] >= PRACTICE_STEPS[key].at(-1)!} onStep={(by) => set({ [key]: stepped(key, t[key], by) })} />
  );
  const outcome = practiceOutcome(t, practiceMoney(state, cash));
  return (
    <>
      {/* Remounted when another device changes it, so the field starts from the saved size. */}
      <BuyingPower key={cash} feed={feed} state={state} cash={cash} onDone={onDone} />
      <Text style={s.group}>Each trade</Text>
      <View style={s.row}>
        <Choice label="Trade size by" value={t.sizeBy} options={SIZES} onPick={(sizeBy) => set({ sizeBy })} />
        <View style={{ flex: 1 }} />
        {t.sizeBy === "risk" ? step("riskPct", "Risk per trade", `${t.riskPct}%`) : step("shares", "Shares per trade", t.shares.toLocaleString("en-US"))}
      </View>
      {/* The trade itself: up to the target, down to the stop, with what each is worth. */}
      <View style={s.trade}>
        <Side name="Target" amount={outcome && t.targetPct > 0 ? money(outcome.gain) : null} color={UI.good} fill={colors.goodBg}>
          {step("targetPct", "Profit target", t.targetPct > 0 ? `+${t.targetPct}%` : "Off")}
        </Side>
        <Side name="Stop" amount={outcome && t.stopPct > 0 ? money(-outcome.loss) : null} color={UI.critical} fill={colors.criticalBg}>
          {step("stopPct", "Stop loss", t.stopPct > 0 ? `−${t.stopPct}%` : "Off")}
        </Side>
        <Svg width={44} height={TRADE_H} viewBox="0 0 44 136" fill="none" strokeWidth={2.4} strokeLinecap="round" strokeLinejoin="round" pointerEvents="none" style={s.picture}>
          <Path stroke={UI.good} opacity={t.targetPct === 0 ? 0.25 : 1} d="M8 68 18 53l6 8 12-34M27 31l9-4 2 11" />
          <Path stroke={UI.critical} opacity={t.stopPct === 0 ? 0.25 : 1} d="M8 68 18 83l6-8 12 34M27 105l9 4 2-11" />
          <Circle cx={8} cy={68} r={4} fill={UI.text} stroke="none" />
        </Svg>
      </View>
      <Text style={s.group}>Orders</Text>
      <Row icon="fee" label="Fee">
        {step("feeUsd", "Fee per trade", `$${t.feeUsd.toFixed(2)}`)}
      </Row>
      <Pressable
        accessibilityRole="switch"
        accessibilityState={{ checked: t.confirm }}
        accessibilityLabel="Confirm orders"
        onPress={() => {
          playHaptic("selection");
          set({ confirm: !t.confirm });
        }}
      >
        <Row icon="confirm" label="Confirm orders">
          <SwitchTrack on={t.confirm} />
        </Row>
      </Pressable>
      <PastTrades feed={feed} trades={trades} onDone={onDone} />
    </>
  );
}

function Row({ icon, label, children }: { icon: IconName; label: string; children: ReactNode }) {
  useThemeVersion();
  return (
    <View style={s.row}>
      <IconTile name={icon} />
      <Text style={s.label}>{label}</Text>
      {children}
    </View>
  );
}

function Side({ name, amount, color, fill, children }: { name: string; amount: string | null; color: string; fill: string; children: ReactNode }) {
  useThemeVersion();
  return (
    <View style={[s.side, { backgroundColor: fill }]}>
      <View style={{ flex: 1 }}>
        <Text style={s.sideName}>{name}</Text>
        {amount && <Text style={[s.amount, { color }]}>{amount}</Text>}
      </View>
      {children}
    </View>
  );
}

/** A number changed by two buttons (chart-web's Stepper): the caller owns the steps, so each press lands on a useful one. */
function Stepper({ label, value, onStep, first, last }: { label: string; value: string; onStep: (by: 1 | -1) => void; first: boolean; last: boolean }) {
  useThemeVersion();
  const press = (by: 1 | -1, off: boolean, name: string, sign: string) => (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${name}: ${label}`}
      accessibilityState={{ disabled: off }}
      disabled={off}
      onPress={() => {
        playHaptic("selection");
        onStep(by);
      }}
      style={({ pressed }) => [s.stepButton, pressed && { backgroundColor: UI.raised }, off && { opacity: 0.3 }]}
    >
      <Text style={s.sign}>{sign}</Text>
    </Pressable>
  );
  return (
    <View style={s.stepper}>
      {press(-1, first, "Less", "−")}
      <Text accessibilityLabel={`${label}: ${value}`} accessibilityLiveRegion="polite" style={s.value}>
        {value}
      </Text>
      {press(1, last, "More", "+")}
    </View>
  );
}

/** The practice account's size. Saving starts the account over with it; the past trades stay. */
function BuyingPower({ feed, state, cash, onDone }: { feed: MobileFeed; state: PaperState | null; cash: number; onDone: () => void }) {
  useThemeVersion();
  const [text, setText] = useState(dollars(cash));
  const [touched, setTouched] = useState(false);
  const next = readStartingCash(text);
  const now = state?.account.buyingPower ?? cash;
  const busy = !!state && (state.positions.some((p) => p.qty !== 0) || state.orders.some((o) => o.status === "open" || o.status === "pending" || o.status === "triggered"));
  // The same amount can be started over with too, once some of it is gone.
  const offer = next !== null && (next !== cash || (touched && now !== cash));
  const save = () => {
    if (next === null || !offer) return;
    playHaptic("success");
    appActions().setSimulatorCash(next);
    feed.sendPaper({ type: "paper.reset" });
    showToast(`Practice starts over with ${dollars(next)}.`);
    onDone();
  };
  return (
    <View style={{ gap: 8 }}>
      <Row icon="wallet" label="Buying power">
        <TextInput accessibilityLabel="Buying power, dollars" value={text} onFocus={() => setTouched(true)} onChangeText={setText} onSubmitEditing={save} keyboardType="decimal-pad" returnKeyType="done" selectTextOnFocus selectionColor={UI.accent} style={s.input} />
      </Row>
      {next === null && (
        <Text accessibilityRole="alert" style={[s.note, { color: UI.warning, textAlign: "right" }]}>
          {dollars(SIM_CASH.min)} to {dollars(SIM_CASH.max)}
        </Text>
      )}
      {offer && (
        <View style={s.buttons}>
          <SheetButton primary label={`Start over with ${dollars(next)}`} onPress={save} />
        </View>
      )}
      {offer && busy && <Text style={s.note}>Drops your open trades</Text>}
    </View>
  );
}

/** Export, and reset: today's trades or all of them, and the account with either. Asks once: trades cannot be brought back. */
function PastTrades({ feed, trades, onDone }: { feed: MobileFeed; trades: readonly PaperTrade[]; onDone: () => void }) {
  useThemeVersion();
  const [asking, setAsking] = useState(false);
  const reset = (today: boolean) => {
    playHaptic("success");
    feed.sendPaper(today ? { type: "paper.trades.clear", today } : { type: "paper.trades.clear" });
    feed.sendPaper({ type: "paper.reset" });
    showToast(today ? "Today's trades deleted." : "All trades deleted.");
    onDone();
  };
  if (asking)
    return (
      <View style={{ gap: 8, marginTop: 8 }}>
        <Text accessibilityRole="header" style={[s.sideName, { textAlign: "center" }]}>
          Delete which trades?
        </Text>
        <View style={s.buttons}>
          <SheetButton label="Today" onPress={() => reset(true)} />
          <SheetButton danger label="All" onPress={() => reset(false)} />
          <SheetButton label="Keep" onPress={() => setAsking(false)} />
        </View>
      </View>
    );
  return (
    <View style={[s.buttons, { marginTop: 8 }]}>
      {/* The spreadsheet as text through the phone's own share sheet: to Drive, mail or a note. A dismissed one is no error. */}
      <SheetButton icon="download" label="Export" disabled={trades.length === 0} onPress={() => void Share.share({ title: "practice-trades.csv", message: tradesCsv(trades) }).catch(() => {})} />
      <SheetButton icon="undo" label="Reset" onPress={() => setAsking(true)} />
    </View>
  );
}

const s = themed(() => StyleSheet.create({
  scroll: { flexGrow: 0 },
  body: { gap: 10, width: "100%", maxWidth: 640, alignSelf: "center" },
  group: { color: UI.textFaint, fontSize: 12, fontFamily: fonts.semibold, marginTop: 8 },
  row: { minHeight: 48, flexDirection: "row", alignItems: "center", gap: 10 },
  label: { flex: 1, color: UI.text, fontSize: 15, fontFamily: fonts.semibold },
  note: { color: UI.textFaint, fontSize: 12, fontFamily: fonts.regular, textAlign: "center" },
  input: { width: 128, height: 46, paddingHorizontal: 12, borderRadius: 12, backgroundColor: UI.bg, color: UI.text, textAlign: "right", fontSize: 20, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  trade: { height: TRADE_H, borderRadius: 14, overflow: "hidden" },
  side: { flex: 1, flexDirection: "row", alignItems: "center", gap: 8, paddingLeft: 60, paddingRight: 8 },
  sideName: { color: UI.text, fontSize: 15, fontFamily: fonts.semibold },
  amount: { fontSize: 14, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  picture: { position: "absolute", left: 8, top: 0 },
  stepper: { flexDirection: "row", alignItems: "center", borderRadius: 12, backgroundColor: UI.bg },
  stepButton: { width: 44, height: 44, borderRadius: 12, alignItems: "center", justifyContent: "center" },
  sign: { color: UI.textDim, fontSize: 20, fontFamily: fonts.regular },
  value: { minWidth: 48, textAlign: "center", color: UI.text, fontSize: 15, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  buttons: { flexDirection: "row", gap: 8 },
}));
