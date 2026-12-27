import { chartSettingsSection, drawingSettingsSection, Icon, SettingsDialog } from "@stockwatcher/chart-web";
import { Tip, TOUCH_HIT, cn } from "@stockwatcher/chart-web/ui";
import { useState } from "react";
import { getAppStore, useApp } from "../state/store.ts";
import { runnersNotifySection } from "../notify/runnersSection.tsx";
import { tradingAccountSection } from "./tradingAccount.tsx";
import { panelsSection } from "../dashboard/panelsSection.tsx";
import { appearanceSection } from "../theme/appearanceSection.tsx";
import { signedInSection } from "./signedIn.tsx";
import { helpSection } from "../help/helpSection.tsx";

/**
 * The app's one Settings dialog (Trading, Runners, Panels, Chart, Drawing and Appearance tabs; the Data tab that let
 * the dashboard read replay went 2026-11-23: the dashboard is live only), rendered once by the Shell so every page
 * shares it. Opened from the rail's footer on wider screens, from a page header's gear on a phone
 * layout (no rail there). Open state is the store's `settingsOpen`.
 */
export function AppSettingsDialog() {
  const [app] = useState(() => getAppStore().getState());
  const open = useApp((s) => s.settingsOpen);
  const chartSettings = useApp((s) => s.chartSettings);
  const drawingSettings = useApp((s) => s.drawingSettings);
  const indicators = useApp((s) => s.indicators);
  const liveAccount = useApp((s) => s.tradingAccount.live);
  const simulatorCash = useApp((s) => s.simulatorCash);
  const dailyLoss = useApp((s) => s.dailyLoss);
  const brokerStatus = useApp((s) => s.brokerStatus);
  const themePref = useApp((s) => s.themePref);
  const hiddenPanels = useApp((s) => s.hiddenPanels);
  const panelOrders = useApp((s) => s.panelOrders);
  return <SettingsDialog open={open} onOpenChange={app.setSettingsOpen} persistKey="sw-settings" sections={[tradingAccountSection(liveAccount, brokerStatus, app.setLiveAccount, simulatorCash, app.setSimulatorCash, dailyLoss, app.setDailyLoss), runnersNotifySection(), panelsSection(hiddenPanels, app.setPanelShown, panelOrders, app.resetPanelOrder), chartSettingsSection(chartSettings, app.setChartSettings, indicators), drawingSettingsSection(drawingSettings, app.setDrawingSettings), appearanceSection(themePref, app.setThemePref), signedInSection(), helpSection(() => app.setSettingsOpen(false))]} />;
}

/**
 * The Settings gear for a page header, used only where there is no rail (the phone layout): a quiet
 * round 28 px chip, raised and accent duotone while its dialog is open; 40 px with a 44 px touch
 * area on a coarse pointer.
 */
export function SettingsButton() {
  const [app] = useState(() => getAppStore().getState());
  const open = useApp((s) => s.settingsOpen);
  return (
    <Tip label="Settings">
      <button
        type="button"
        aria-label="Settings"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => app.setSettingsOpen(true)}
        className={cn(
          "relative inline-grid size-7 shrink-0 place-items-center rounded-full text-muted-foreground outline-none transition-colors hover:bg-bg-row hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:size-10 [&_svg]:size-3.5",
          TOUCH_HIT,
          open ? "bg-bg-raised text-primary" : "bg-card",
        )}
      >
        <Icon name="settings" />
      </button>
    </Tip>
  );
}
