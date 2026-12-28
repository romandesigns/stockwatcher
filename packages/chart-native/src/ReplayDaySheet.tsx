import { themed, useThemeVersion } from "./liveTheme.ts";
import { formatSymbolCount, type ReplayDayOption, type ReplayScope, withAlpha } from "@stockwatcher/chart-core";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { Sheet } from "./sheets.tsx";
import { Icon, Segmented, UI } from "./ui.tsx";

/**
 * The replay day picker, the phone's twin of chart-web's ReplayDayMenu: the
 * archive's days, most recent first, in the Indicators sheet's row design
 * (the current day on the row colour with the accent check, the only accent
 * here). Fixture days carry the warning-tone tag so synthetic data never
 * passes for a real session. Picking a day closes the sheet; the server then
 * rebuilds the replay on it and resends every snapshot, so there is nothing
 * to confirm here. Picking the current day just closes it.
 */
export function ReplayDaySheet({
  open,
  onClose,
  days,
  day,
  onSelect,
  scope,
  onScopeChange,
  reducedMotion,
}: {
  open: boolean;
  onClose: () => void;
  days: readonly ReplayDayOption[];
  /** The day being replayed, "YYYY-MM-DD". */
  day: string | null;
  onSelect: (day: string) => void;
  /**
   * Replay only the charts' stocks (`chart`, quick) or the whole market (`market`, every panel, a
   * minute or more per day), as in the web's day menu. Undefined (an older server): no such choice.
   */
  scope?: ReplayScope;
  onScopeChange?: (scope: ReplayScope) => void;
  reducedMotion?: boolean;
}) {
  useThemeVersion();
  return (
    <Sheet open={open} onClose={onClose} title="Replay day" reducedMotion={reducedMotion}>
      {scope && onScopeChange && (
        <Segmented
          fill
          style={s.scope}
          options={[
            { value: "chart", label: "This stock", a11y: "This stock, starts at once" },
            { value: "market", label: "Whole market", a11y: "Whole market, every panel" },
          ]}
          value={scope}
          onChange={(v) => v !== scope && onScopeChange(v)}
        />
      )}
      <Text style={s.caption}>Switching days restarts the replay and resets the simulated account.</Text>
      <ScrollView showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false}>
        {days.length === 0 ? (
          <Text style={s.empty}>No archived days.</Text>
        ) : (
          days.map((d) => {
            const current = d.value === day;
            return (
              <Pressable
                key={d.value}
                accessibilityRole="radio"
                accessibilityState={{ checked: current }}
                accessibilityLabel={`${d.longLabel}${d.fixture ? ", fixture data" : ""}, ${formatSymbolCount(d.symbols)}`}
                onPress={() => {
                  onClose();
                  if (!current) onSelect(d.value);
                }}
                // The current day is marked by its accent check alone, not a filled row (the
                // same rule as the Indicators and Chart settings lists); a press still lights it.
                style={({ pressed }) => [s.row, pressed && { backgroundColor: UI.raised }]}
              >
                <Text style={s.label}>{d.label}</Text>
                {d.fixture && <Text style={s.fixture}>FIXTURE</Text>}
                <View style={s.right}>
                  <Text style={s.count}>{d.symbols.toLocaleString("en-US")}</Text>
                  {/* Fixed width, so the counts line up whether or not the row has the check. */}
                  <View style={s.check}>{current && <Icon name="check" color={UI.accent} size={14} />}</View>
                </View>
              </Pressable>
            );
          })
        )}
      </ScrollView>
    </Sheet>
  );
}

const s = themed(() => StyleSheet.create({
  scope: { marginBottom: 14 },
  caption: { color: UI.textFaint, fontSize: 11, marginTop: -4, marginBottom: 10 },
  row: { minHeight: 48, flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 10, borderRadius: 10 },
  label: { color: UI.text, fontSize: 14, fontVariant: ["tabular-nums"] },
  fixture: { color: UI.warning, fontSize: 9, fontWeight: "600", letterSpacing: 0.6, backgroundColor: withAlpha(UI.warning, 0.14), borderRadius: 4, paddingHorizontal: 6, paddingVertical: 2, overflow: "hidden" },
  right: { marginLeft: "auto", flexDirection: "row", alignItems: "center", gap: 6 },
  count: { color: UI.textFaint, fontSize: 11, fontVariant: ["tabular-nums"] },
  check: { width: 16, alignItems: "flex-end" },
  empty: { color: UI.textFaint, fontSize: 12, paddingVertical: 8 },
}));
