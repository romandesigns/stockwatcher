import { alpacaUnavailable, readStartingCash, SIM_CASH, type BrokerStatus, type LiveAccount } from "@stockwatcher/app-state";
import type { IconName } from "@stockwatcher/chart-core";
import { themed, Icon, playHaptic, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { useState } from "react";
import { Pressable, StyleSheet, Text, TextInput, View } from "react-native";

const OPTIONS: readonly { value: LiveAccount; icon: IconName; name: string; description: string }[] = [
  {
    value: "simulator",
    icon: "gauge",
    name: "Simulator",
    description: "Orders fill on our own server against the live tape. Nothing leaves the app.",
  },
  {
    value: "alpaca_paper",
    icon: "trade",
    name: "Alpaca paper",
    description: "Orders go to your Alpaca paper account: paper money, real market rules. Outside 9:30–16:00 ET only limit orders are accepted.",
  },
];

function statusLine(st: BrokerStatus): { text: string; color: string } | null {
  if (alpacaUnavailable(st)) return { text: `Not configured. ${st.message}`, color: UI.warning };
  if (st.state === "live") return { text: "Connected", color: UI.good };
  if (st.state === "connecting" || st.state === "down") return { text: st.message || "Connecting…", color: UI.textFaint };
  return null;
}

/**
 * Settings → Trading (the web's TradingAccountPanel): which account the LIVE market's chart orders
 * go to. Replay always uses the simulator. The chosen row spends the accent on its icon and check.
 */
export function TradingAccountPanel({ account, status, onChange, cash, onCash }: { account: LiveAccount; status: BrokerStatus; onChange: (a: LiveAccount) => void; cash: number; onCash: (dollars: number) => void }) {
  useThemeVersion();
  return (
    <View style={s.stack}>
    <View accessibilityRole="radiogroup" style={s.list}>
      {OPTIONS.map((o) => {
        const on = o.value === account;
        const line = o.value === "alpaca_paper" ? statusLine(status) : null;
        return (
          <Pressable
            key={o.value}
            accessibilityRole="radio"
            accessibilityState={{ checked: on }}
            accessibilityLabel={`${o.name}. ${o.description}${line ? `. ${line.text}` : ""}`}
            onPress={() => {
              playHaptic("selection");
              onChange(o.value);
            }}
            style={({ pressed }) => [s.row, (pressed || on) && { backgroundColor: UI.row }]}
          >
            <Icon name={o.icon} color={on ? UI.accent : UI.textDim} size={18} />
            <View style={s.text}>
              <Text style={s.name}>{o.name}</Text>
              <Text style={s.description}>{o.description}</Text>
              {line && <Text style={[s.description, { color: line.color }]}>{line.text}</Text>}
            </View>
            <View style={{ opacity: on ? 1 : 0 }}>
              <Icon name="check" color={UI.accent} size={14} />
            </View>
          </Pressable>
        );
      })}
      <Text style={[s.description, s.foot]}>Applies to the live market on every device. Replay practice always uses the simulator.</Text>
    </View>
    {/* Remounted when another device changes it, so the field starts from the saved size. */}
    <SimulatorCash key={cash} cash={cash} onCash={onCash} />
    </View>
  );
}

/** The simulator's account size (the web's field): practice with the money there really is. */
function SimulatorCash({ cash, onCash }: { cash: number; onCash: (dollars: number) => void }) {
  useThemeVersion();
  const [text, setText] = useState(cash.toLocaleString("en-US"));
  const next = readStartingCash(text);
  const ready = next !== null && next !== cash;
  const save = () => {
    if (next === null || !ready) return;
    playHaptic("selection");
    onCash(next);
  };
  return (
    <View style={s.cash}>
      <Text style={s.name}>Simulator starts with</Text>
      <View style={s.cashRow}>
        <Text style={s.name}>$</Text>
        <TextInput accessibilityLabel="Simulator starts with, dollars" value={text} onChangeText={setText} onSubmitEditing={save} keyboardType="number-pad" returnKeyType="done" selectTextOnFocus style={s.input} />
        <Pressable accessibilityRole="button" accessibilityState={{ disabled: !ready }} disabled={!ready} onPress={save} style={({ pressed }) => [s.save, !ready && { opacity: 0.5 }, pressed && { backgroundColor: UI.raised }]}>
          <Text style={s.name}>Save</Text>
        </Pressable>
      </View>
      <Text style={[s.description, next === null && { color: UI.warning }]}>{next === null ? `Enter $${SIM_CASH.min} to $${SIM_CASH.max.toLocaleString("en-US")}.` : "For live and practice. An account with trades in it changes at its next reset."}</Text>
    </View>
  );
}

const s = themed(() => StyleSheet.create({
  stack: { gap: 20 },
  cash: { gap: 8, paddingHorizontal: 12 },
  cashRow: { flexDirection: "row", alignItems: "center", gap: 8 },
  input: { width: 140, minHeight: 44, paddingHorizontal: 12, borderRadius: 10, backgroundColor: UI.row, color: UI.text, fontSize: 16, fontVariant: ["tabular-nums"] },
  save: { minHeight: 44, justifyContent: "center", paddingHorizontal: 16, borderRadius: 10, backgroundColor: UI.row },
  list: { gap: 4 },
  row: { minHeight: 56, flexDirection: "row", alignItems: "flex-start", gap: 12, paddingHorizontal: 12, paddingVertical: 10, borderRadius: 10 },
  text: { flex: 1, gap: 2 },
  name: { color: UI.text, fontSize: 15, fontWeight: "500" },
  description: { color: UI.textFaint, fontSize: 12, lineHeight: 16 },
  foot: { paddingHorizontal: 12, paddingTop: 4 },
}));
