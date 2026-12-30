import { cn } from "@stockwatcher/chart-web/ui";
import { tickerPageHash, tickerPageOf, type NoticesChannel, type TickerChannel } from "@stockwatcher/shared";
import { useState } from "react";
import { ConnectionGate } from "../ConnectionGate.tsx";
import { NavToggle } from "../nav/NavToggle.tsx";
import { useHasRail } from "../nav/navRail.ts";
import { SettingsButton } from "../nav/settings.tsx";
import { useHash } from "../nav/routes.ts";
import { OpportunityHost } from "../opportunity/OpportunityCard.tsx";
import { NotificationLog } from "./NotificationLog.tsx";
import { ScorecardView } from "./ScorecardView.tsx";
import { TickerPage } from "./TickerPage.tsx";
import { TradesView } from "./TradesView.tsx";
import { useTickerAvailable } from "./useTickerPage.ts";

/**
 * Insights (owner, 2026-10-26: "create an insight page where we can display a notification
 * log"): three tabs, the notification log (every notice the server decided, sent or held and why,
 * from the ledger), the daily scorecard and the review of his own trades. It connects like every page, which is what brings the
 * sign-in when the server needs a token.
 */
export function InsightsPage() {
  return <ConnectionGate source="live">{(c) => (
        <>
          <Insights notices={c.feed.notices} ticker={c.feed.ticker} />
          <OpportunityHost feed={c.feed} source="live" />
        </>
      )}</ConnectionGate>;
}

type Tab = "notifications" | "scorecard" | "trades";
const TABS: readonly { id: Tab; label: string }[] = [
  { id: "notifications", label: "Notifications" },
  { id: "scorecard", label: "Scorecard" },
  { id: "trades", label: "My trades" },
];

// The ticker page's history entry says it was opened from the log (history.state, so it holds
// per entry: it survives the day switcher, and a later shared link or a visit after leaving by the
// nav never inherits it): then Back is the browser's back (the log's entry is right behind it).
// Opened from a shared link instead, Back replaces the page with the log.
const FROM_LOG = "insightsTickerFromLog";
const openedFromLog = () => (window.history.state as Record<string, unknown> | null)?.[FROM_LOG] === true;

function Insights({ notices, ticker }: { notices?: NoticesChannel; ticker?: TickerChannel }) {
  const hasRail = useHasRail();
  const [tab, setTab] = useState<Tab>("notifications");
  // The log's day outlives the log, which unmounts while the ticker page shows (its ticker filter
  // does not: back from the ticker page clears it, as designed).
  const [day, setDay] = useState<string | null>(null);
  const [today, setToday] = useState<string | null>(null);
  const tickerPages = useTickerAvailable(ticker) === true;
  const page = tickerPageOf(useHash());
  if (page) {
    const back = () => {
      if (openedFromLog()) window.history.back();
      else window.location.replace("#/insights");
    };
    return (
      <div className="@container/insights flex h-full min-h-0 flex-col gap-3 p-3 text-foreground @3xl/insights:px-6 @3xl/insights:py-4">
        <TickerPage channel={ticker} want={page} onBack={back} />
      </div>
    );
  }
  const openTicker = (symbol: string, d: string) => {
    window.location.hash = tickerPageHash(symbol, d);
    // The hash assignment has already made the page's entry current; mark that entry.
    window.history.replaceState({ ...((window.history.state as object | null) ?? {}), [FROM_LOG]: true }, "");
  };
  return (
    <div className="@container/insights flex h-full min-h-0 flex-col gap-4 p-3 text-foreground @3xl/insights:px-6 @3xl/insights:py-4">
      <header className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {hasRail && <NavToggle />}
        <h1 className="m-0 text-base font-semibold tracking-tight">Insights</h1>
        <div role="tablist" aria-label="Insights" className={cn("inline-flex rounded-[9px] bg-card p-0.5", !hasRail && "@max-lg/insights:order-last @max-lg/insights:w-full")}>
          {TABS.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              id={`insights-tab-${t.id}`}
              aria-selected={tab === t.id}
              aria-controls={`insights-panel-${t.id}`}
              onClick={() => setTab(t.id)}
              className={cn(
                "inline-flex h-7 flex-auto items-center justify-center rounded-[7px] px-2.5 text-[13px] font-semibold outline-none transition-colors duration-150 pointer-coarse:h-11 focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none",
                tab === t.id ? "bg-bg-raised text-foreground" : "text-muted-foreground hover:text-foreground",
              )}
            >
              {t.label}
            </button>
          ))}
        </div>
        {!hasRail && (
          <div className="ml-auto">
            <SettingsButton />
          </div>
        )}
      </header>
      <div role="tabpanel" id={`insights-panel-${tab}`} aria-labelledby={`insights-tab-${tab}`} className="flex min-h-0 flex-1 flex-col">
        {tab === "notifications" ? <NotificationLog notices={notices} dayState={{ day, setDay, today, setToday }} tickerPages={tickerPages} onOpenTicker={openTicker} /> : tab === "scorecard" ? <ScorecardView /> : <TradesView />}
      </div>
    </div>
  );
}
