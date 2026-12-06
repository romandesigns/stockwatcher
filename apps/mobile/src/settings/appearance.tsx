import { playHaptic, Segmented, themed, UI, useThemeVersion, type SettingsSheetSection } from "@stockwatcher/chart-native";
import { THEME_PREFS, type ThemePref } from "@stockwatcher/shared";
import { StyleSheet, Text, View } from "react-native";

import { useApp } from "../state/store";
import { fonts } from "../theme";

const LABEL: Record<ThemePref, string> = { system: "System", dark: "Dark", light: "Light" };

/**
 * Settings → Appearance (owner, 2026-12-06: light mode): System (default, follows the phone's
 * dark/light setting live), Dark or Light. Synced through app-state, so every device follows one
 * choice; App.tsx applies it (useAppliedTheme).
 */
export function appearanceSection(): SettingsSheetSection {
  return {
    id: "appearance",
    label: "Appearance",
    icon: "color",
    description: "Dark, light, or follow the phone.",
    render: () => <AppearancePanel />,
  };
}

function AppearancePanel() {
  useThemeVersion();
  const pref = useApp((s) => s.themePref);
  const setPref = useApp((s) => s.setThemePref);
  return (
    <View style={s.list}>
      <Text style={s.heading} accessibilityRole="header">
        Theme · every device
      </Text>
      <Segmented
        fill
        options={THEME_PREFS.map((p) => ({ value: p, label: LABEL[p], a11y: `${LABEL[p]} theme` }))}
        value={pref}
        onChange={(p) => {
          playHaptic("selection");
          setPref(p);
        }}
      />
      <Text style={s.note}>{pref === "system" ? "Follows the phone's dark or light setting." : `Always ${LABEL[pref].toLowerCase()}.`}</Text>
    </View>
  );
}

const s = themed(() =>
  StyleSheet.create({
    list: { gap: 8, paddingHorizontal: 12 },
    heading: { color: UI.textFaint, fontSize: 11, fontFamily: fonts.semibold, letterSpacing: 0.6, textTransform: "uppercase" },
    note: { color: UI.textDim, fontSize: 12, fontFamily: fonts.regular },
  }),
);
