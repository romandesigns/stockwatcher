import type { HiddenPanels } from "@stockwatcher/app-state";
import type { SettingsDialogSection } from "@stockwatcher/chart-web";
import { Switch } from "@stockwatcher/chart-web/ui";
import { BOTTOM_PANELS, PANEL_LABEL, panelOnPage, SIDE_PANELS, type DashboardPanel, type PanelPage } from "@stockwatcher/shared";

const PAGES: readonly { id: PanelPage; label: string }[] = [
  { id: "dashboard", label: "Dashboard" },
  { id: "practice", label: "Practice" },
];
const GROUPS: readonly { label: string; panels: readonly DashboardPanel[] }[] = [
  { label: "Right column", panels: SIDE_PANELS },
  { label: "Bottom row", panels: BOTTOM_PANELS },
];
const COLUMNS = "grid grid-cols-[minmax(0,1fr)_4.75rem_4.75rem] items-center gap-x-1";

/**
 * Settings → Panels (owner, 2026-12-26): a switch per panel and page. A panel switched off gives
 * its space back to the others; one left on still shows only while it has something in it. Synced
 * (app-state `panels`), so web and desktop agree; the two pages never move each other.
 */
export function panelsSection(hidden: HiddenPanels, onChange: (page: PanelPage, panel: DashboardPanel, shown: boolean) => void): SettingsDialogSection {
  return {
    id: "panels",
    label: "Panels",
    icon: "dashboard",
    description: "Which panels each page may show. A panel with nothing in it stays hidden.",
    render: () => (
      <div className="flex flex-col gap-4 px-0.5">
        {GROUPS.map((g) => (
          <section key={g.label} aria-label={g.label} className="flex flex-col">
            <div className={`${COLUMNS} px-2 pb-1 text-[11px] text-text-faint`}>
              <h3 className="m-0 text-[11px] font-medium text-muted-foreground">{g.label}</h3>
              {PAGES.map((p) => (
                <span key={p.id} aria-hidden className="text-center">
                  {p.label}
                </span>
              ))}
            </div>
            {g.panels.map((panel) => (
              <div key={panel} className={`${COLUMNS} min-h-10 rounded-lg px-2 pointer-coarse:min-h-11`}>
                <span className="truncate text-[13px] text-foreground">{PANEL_LABEL[panel]}</span>
                {PAGES.map((p) =>
                  panelOnPage(panel, p.id) ? (
                    // The label is the whole cell, so a finger has 44px to hit.
                    <label key={p.id} className="grid h-full cursor-pointer place-items-center rounded-lg transition-colors hover:bg-bg-row">
                      <Switch checked={!hidden[p.id].includes(panel)} onCheckedChange={(on) => onChange(p.id, panel, on)} aria-label={`${PANEL_LABEL[panel]} on ${p.label}`} />
                    </label>
                  ) : (
                    <span key={p.id} aria-hidden className="text-center text-xs text-text-faint">
                      –
                    </span>
                  ),
                )}
              </div>
            ))}
          </section>
        ))}
      </div>
    ),
  };
}
