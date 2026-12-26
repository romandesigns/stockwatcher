import type { HiddenPanels, PanelOrders } from "@stockwatcher/app-state";
import type { SettingsDialogSection } from "@stockwatcher/chart-web";
import { Button, Switch } from "@stockwatcher/chart-web/ui";
import { BOTTOM_PANELS, DEFAULT_PANEL_ORDER, PANEL_LABEL, panelOnPage, samePanelOrder, SIDE_PANELS, type DashboardPanel, type PanelPage } from "@stockwatcher/shared";
import { Reveal } from "./Reveal.tsx";

const PAGES: readonly { id: PanelPage; label: string }[] = [
  { id: "dashboard", label: "Dashboard" },
  { id: "practice", label: "Practice" },
];
/** One list: a panel can sit in either group, and in a different one on each page. */
const PANELS: readonly DashboardPanel[] = [...SIDE_PANELS, ...BOTTOM_PANELS];
const COLUMNS = "grid grid-cols-[minmax(0,1fr)_4.75rem_4.75rem] items-center gap-x-1";

/**
 * Settings → Panels (owner, 2026-12-26): a switch per panel and page. A panel switched off gives
 * its space back to the others; one left on still shows only while it has something in it. Synced
 * (app-state `panels`), so web and desktop agree; the two pages never move each other. A page whose
 * panels were moved (dragged onto each other) offers "Reset layout" at the top of its column.
 */
export function panelsSection(
  hidden: HiddenPanels,
  onChange: (page: PanelPage, panel: DashboardPanel, shown: boolean) => void,
  orders: PanelOrders,
  onReset: (page: PanelPage) => void,
): SettingsDialogSection {
  const moved = (p: PanelPage) => !samePanelOrder(orders[p], DEFAULT_PANEL_ORDER);
  return {
    id: "panels",
    label: "Panels",
    icon: "dashboard",
    description: "Which panels each page may show. A panel with nothing in it stays hidden. Drag a panel by its heading onto another to swap them.",
    render: () => (
      <section aria-label="Panels per page" className="flex flex-col px-0.5">
        <div aria-hidden className={`${COLUMNS} px-2 pb-1 text-[11px] text-text-faint`}>
          <span />
          {PAGES.map((p) => (
            <span key={p.id} className="text-center">
              {p.label}
            </span>
          ))}
        </div>
        <Reveal show={PAGES.some((p) => moved(p.id))}>
          <div className={`${COLUMNS} min-h-10 px-2 pointer-coarse:min-h-12`}>
            <span className="truncate text-[13px] text-foreground">Reset layout</span>
            {PAGES.map((p) =>
              moved(p.id) ? (
                <Button key={p.id} variant="secondary" size="sm" className="w-full pointer-coarse:h-11" onClick={() => onReset(p.id)} aria-label={`Reset layout on ${p.label}`}>
                  Reset
                </Button>
              ) : (
                <span key={p.id} />
              ),
            )}
          </div>
        </Reveal>
        {PANELS.map((panel) => (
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
    ),
  };
}
