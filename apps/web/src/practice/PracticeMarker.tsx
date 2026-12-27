import type { PaperState } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { Button, cn, Popover, PopoverContent, PopoverTrigger, Tip } from "@stockwatcher/chart-web/ui";
import type { OffPanel } from "./offPanels.ts";
import { money } from "@stockwatcher/app-state";

/**
 * What practice is and which live panels it does not have yet, behind a small button in the replay
 * dialog. The header's own marker is the replay player (chart-web ReplayPlayer): it says Practice
 * and the day, and never looks like live.
 */
export function AboutPractice({ day, off }: { day: string | null; off: readonly OffPanel[] }) {
  return (
    <Popover>
      <PopoverTrigger render={<Button variant="ghost" size="icon" aria-label="About practice" className="text-muted-foreground" />}>
        <Icon name="help" />
      </PopoverTrigger>
      <PopoverContent side="bottom" align="end" className="w-72">
        <div className="flex flex-col gap-2 text-xs">
          <p className="m-0 text-sm font-semibold text-foreground">Practice{day ? ` · ${day}` : ""}</p>
          <p className="m-0 text-muted-foreground">A recorded day on the replay clock, with a simulated account that starts flat on every seek or day switch. Nothing on this page is live market data.</p>
          <p className="m-0 text-muted-foreground">Practice alerts show here only, marked Practice: never on your phone or as a system notification. Real alerts that fire meanwhile are marked Live.</p>
          <div className="flex flex-col gap-1">
            <p className="m-0 font-semibold text-foreground">Not in practice yet</p>
            <ul className="m-0 flex list-none flex-col gap-0.5 p-0 text-text-faint">
              {off.map((p) => (
                <li key={p.id}>{p.label}: live market only for now</li>
              ))}
              <li>Research shadow alerts (N1, c4, x-halt, x-float, gap/ctx, rw2, b-good)</li>
            </ul>
          </div>
        </div>
      </PopoverContent>
    </Popover>
  );
}

/**
 * "Not in practice yet: …": the panels a live session would show that this one cannot, said once
 * in a quiet line rather than as empty panels (a panel with no items is hidden, owner 2026-10-22).
 */
export function NotInPractice({ panels, className }: { panels: readonly OffPanel[]; className?: string }) {
  if (panels.length === 0) return null;
  const names = panels.map((p) => p.label).join(", ");
  return (
    <Tip label={`${names}: live market only for now. They open here once they run on the replay clock. Research shadow alerts are not in practice yet either.`}>
      <span className={cn("min-w-0 truncate text-xs text-text-faint", className)}>Not in practice yet: {names}</span>
    </Tip>
  );
}

/**
 * The practice account at a glance: realized P&L (good/critical only because they carry meaning)
 * and how many positions are open. The chart's toolbar shows the shown ticker's position itself.
 */
export function PaperSummary({ state, className }: { state: PaperState | null; className?: string }) {
  if (!state) return null;
  const pnl = state.account.realizedPnl;
  const open = state.positions.filter((p) => p.qty !== 0).length;
  return (
    <Tip label="The practice account (simulated). It starts flat again on every seek or day switch.">
      <span className={cn("inline-flex shrink-0 items-baseline gap-1.5 text-xs", className)}>
        <span className="text-text-faint">Paper P&amp;L</span>
        <span className={cn("font-mono tabular-nums", pnl > 0 ? "text-good" : pnl < 0 ? "text-critical" : "text-muted-foreground")}>{money(pnl)}</span>
        {open > 0 && <span className="text-text-faint">· {open} open</span>}
      </span>
    </Tip>
  );
}
