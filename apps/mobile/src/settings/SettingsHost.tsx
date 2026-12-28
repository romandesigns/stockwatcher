import { chartSettingsSection, drawingSettingsSection, SettingsSheet } from "@stockwatcher/chart-native";
import { useEffect, useState } from "react";

import { useReducedMotion } from "../motion/useReducedMotion";
import { useThemeStore } from "../themeStore";
import { appearanceSection } from "./appearance";
import { appActions, useApp } from "../state/store";
import { rocketSection } from "./rocketWatch";
import { tradingAccountSection } from "./tradingAccount";
import { helpSection } from "../help/helpSection";
import { openHelp } from "../navigation/ref";
import { UpdateFooter } from "../updates/UpdateFooter";

/**
 * The app's one Settings sheet, opened by the Settings tab (owner, 2026-10-19: the tab bar was
 * missing it) or the Chart tab's gear; both set the store's `settingsOpen`. It lives on the
 * dashboard, the first tab, which is mounted as soon as the store has loaded and stays mounted,
 * so the sheet opens from any tab (the Chart tab only mounts once visited).
 */
export function SettingsHost() {
  const [app] = useState(appActions);
  const open = useApp((s) => s.settingsOpen);
  const chartSettings = useApp((s) => s.chartSettings);
  const drawingSettings = useApp((s) => s.drawingSettings);
  // The shared indicator set, for the per-indicator legend switches (ids are the same on every chart).
  const indicators = useApp((s) => s.indicators);
  const liveAccount = useApp((s) => s.tradingAccount.live);
  const simulatorCash = useApp((s) => s.simulatorCash);
  const dailyLoss = useApp((s) => s.dailyLoss);
  const brokerStatus = useApp((s) => s.brokerStatus);
  const reducedMotion = useReducedMotion();
  // The synced theme setting into the theme store (cached on this phone for the next launch).
  const themePref = useApp((s) => s.themePref);
  useEffect(() => useThemeStore.getState().setPref(themePref), [themePref]);
  return (
    <SettingsSheet
      open={open}
      onClose={() => app.setSettingsOpen(false)}
      sections={[tradingAccountSection(liveAccount, brokerStatus, app.setLiveAccount, simulatorCash, app.setSimulatorCash, dailyLoss, app.setDailyLoss), chartSettingsSection(chartSettings, app.setChartSettings, indicators), drawingSettingsSection(drawingSettings, app.setDrawingSettings, reducedMotion), rocketSection(), appearanceSection(), helpSection(() => {
        app.setSettingsOpen(false);
        openHelp();
      })]}
      footer={<UpdateFooter />}
      reducedMotion={reducedMotion}
    />
  );
}
