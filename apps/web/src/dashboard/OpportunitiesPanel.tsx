import { Icon } from "@stockwatcher/chart-web";
import { cn, ScrollArea } from "@stockwatcher/chart-web/ui";
import { opportunityRecord, opportunitySections, opportunityToday, type OpportunitiesState, type OpportunityRowView, type SetupVerdict } from "@stockwatcher/shared";
import { memo } from "react";
import { PlanButton } from "../opportunity/PlanButton.tsx";
import { useEvidence } from "../opportunity/useEvidence.ts";
import { useTickerPress } from "../lib/useTickerPress.ts";
import { PanelGrip } from "./PanelGrip.tsx";
import { Reveal } from "./Reveal.tsx";

const VERDICT_TONE: Record<SetupVerdict, string> = { proven: "bg-good-bg text-good", unproven: "bg-secondary text-muted-foreground", losing: "bg-critical-bg text-critical" };
const LEAD: Record<OpportunityRowView["tone"], string> = { accent: "text-primary", good: "text-good", critical: "text-critical", muted: "text-foreground" };
const BAR: Record<OpportunityRowView["tone"], string> = { accent: "bg-primary", good: "bg-good", critical: "bg-critical", muted: "bg-muted-foreground/60" };

/**
 * Opportunities (owner, 2026-12-26: "a short Opportunities list, separate from the alerts"): the
 * stocks an alert fired on that can also be traded cheaply enough, what to wait for, and how the
 * pretend trades went (server crates/server/src/opportunity, shared opportunities.ts). Quiet: it
 * never rings. Its record after costs stands above the rows, always, because the rule has not
 * earned money yet. Only a stock at its entry spends the accent. Pressing a row loads the chart;
 * the button beside it opens the sized practice trade.
 */
export function OpportunitiesPanelView({ state, onPick }: { state: OpportunitiesState; onPick: (symbol: string) => void }) {
  const evidence = useEvidence();
  const m = state.snapshot;
  if (!m) return null;
  const record = opportunityRecord(m, evidence?.["dip-1"]);
  const today = opportunityToday(m);
  return (
    <aside aria-labelledby="opportunities-title" data-panel="opportunities" className="@container/opps flex h-full min-h-0 min-w-0 flex-col gap-2 rounded-xl bg-card p-2.5">
      <div data-panel-header className="relative flex min-w-0 items-center gap-2 px-1">
        <PanelGrip />
        <Icon name="trade" className="size-4 shrink-0 text-muted-foreground" />
        <h2 id="opportunities-title" className="panel-title truncate">
          Opportunities
        </h2>
        <span data-testid="opportunities-verdict" className={cn("ml-auto shrink-0 rounded-full px-2 py-0.5 text-[11px] font-medium", VERDICT_TONE[record.verdict])}>
          {record.label}
        </span>
      </div>
      <p className="m-0 px-1 text-[11px] leading-snug text-text-faint">{record.text}</p>
      {!state.connected && (
        <p className="m-0 flex items-center gap-1.5 px-1 text-[11px] text-warning" role="status">
          <span className="size-1.5 rounded-full bg-warning" aria-hidden />
          Reconnecting · last known state
        </p>
      )}
      <ScrollArea className={cn("min-h-0 flex-1 transition-opacity duration-200", !state.connected && "opacity-60")} viewportClassName="h-full">
        <div className="flex flex-col gap-3">
          {opportunitySections(m).map((s) => (
            <section key={s.id} aria-label={s.title} className="flex flex-col gap-1.5">
              <h3 className="m-0 flex items-baseline justify-between gap-2 px-1 text-[11px] font-medium text-muted-foreground">
                {s.title}
                {s.id === "tests" && today && <span className="truncate font-normal text-text-faint tabular-nums">{today}</span>}
              </h3>
              <ul aria-label={s.title} className="m-0 grid list-none grid-cols-1 gap-1.5 p-0 @[34rem]/opps:grid-cols-2 @[34rem]/opps:[&>li:nth-child(odd):last-child]:col-span-2">
                {s.rows.map((r) => (
                  <li key={r.key} className="min-w-0">
                    <Reveal show className="h-full" innerClassName="h-full">
                      <Row row={r} onPick={onPick} />
                    </Reveal>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      </ScrollArea>
    </aside>
  );
}

const Row = memo(
  function Row({ row: r, onPick }: { row: OpportunityRowView; onPick: (symbol: string) => void }) {
    const press = useTickerPress(r.symbol, () => onPick(r.symbol));
    return (
      <div className="flex h-full items-center rounded-lg bg-bg-row pr-1 transition-colors duration-150 hover:bg-bg-raised motion-reduce:transition-none">
        <button
          type="button"
          {...press}
          data-opportunity={r.symbol}
          aria-label={`${r.aria}. Load into the selected chart`}
          className="flex min-w-0 flex-1 cursor-pointer touch-manipulation flex-col gap-1 rounded-lg px-2.5 py-2 text-left outline-none select-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11"
        >
          <span className="flex min-w-0 items-baseline justify-between gap-2 font-mono">
            <span className="text-sm font-semibold text-foreground">{r.symbol}</span>
            <span className={cn("truncate text-[13px] font-medium tabular-nums", LEAD[r.tone])}>{r.lead}</span>
          </span>
          <span aria-hidden className="h-1 overflow-hidden rounded-full bg-foreground/10">
            <span className={cn("block h-full origin-left rounded-full transition-transform duration-300 motion-reduce:transition-none", BAR[r.tone])} style={{ transform: `scaleX(${r.bar})` }} />
          </span>
          <span className="truncate text-[11px] text-text-faint tabular-nums">{r.detail}</span>
        </button>
        {r.alert ? <PlanButton from={() => r.alert} className="pointer-coarse:size-11" /> : <span aria-hidden className="size-7 shrink-0 pointer-coarse:size-11" />}
      </div>
    );
  },
  (a, b) => a.onPick === b.onPick && a.row.aria === b.row.aria && a.row.bar === b.row.bar && a.row.tone === b.row.tone,
);
