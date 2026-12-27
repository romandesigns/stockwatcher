import { brokerOf, formatPrice, formatSize } from "@stockwatcher/chart-core";
import { AccountBadge, Icon, type ChartTrading } from "@stockwatcher/chart-web";
import { Button, Dialog, DialogClose, DialogContent, DialogTitle, ScrollArea } from "@stockwatcher/chart-web/ui";
import { accountBalance, lateNote, opportunityOrder, orderBlocked, planFor, planPrice, recordTitle, spreadView, tradeWarnings, type TradeCheck, TESTED_PLAN, type OpportunityAlert, type OpportunityPlan, type SetupEvidence } from "@stockwatcher/shared";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { usePaperTrading } from "../feed/usePaperTrading.ts";
import type { ChartFeed } from "../feed/types.ts";
import { showToast } from "../lib/toastStore.ts";
import { getOpportunity, openOpportunity, subscribeOpportunity } from "./store.ts";
import { SetupRecord } from "./SetupRecord.tsx";
import { useTradeCheck } from "../feed/useTradeCheck.ts";
import { useEvidence } from "./useEvidence.ts";
import { useLivePrice } from "./useLivePrice.ts";

const money = (v: number) => `$${Math.abs(v).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;

type Market = "live" | "replay";

/** Mounted once per page: the card for whichever alert was picked, trading in that page's account. */
export function OpportunityHost({ feed, source }: { feed: ChartFeed; source: Market }) {
  const alert = useSyncExternalStore(subscribeOpportunity, getOpportunity, getOpportunity);
  // The last alert stays drawn while the dialog animates out.
  const [shown, setShown] = useState<OpportunityAlert | null>(alert);
  if (alert && alert !== shown) setShown(alert);
  useEffect(() => () => openOpportunity(null), []);
  return (
    <Dialog open={alert !== null} onOpenChange={(o: boolean) => !o && openOpportunity(null)}>
      <DialogContent className="max-w-sm overflow-hidden">{shown && <Connected key={`${shown.symbol}:${shown.kind}:${shown.at}`} alert={shown} feed={feed} source={source} />}</DialogContent>
    </Dialog>
  );
}

function Connected({ alert, feed, source }: { alert: OpportunityAlert; feed: ChartFeed; source: Market }) {
  const trading = usePaperTrading(feed);
  const live = useLivePrice(feed.quoteSearch, alert.symbol);
  const evidence = useEvidence();
  const check = useTradeCheck(alert.symbol, source, alert.past);
  return <OpportunityCard alert={alert} price={live.price} now={live.now} check={check} evidence={evidence === null ? null : (evidence[alert.kind] ?? "none")} trading={trading} onDone={() => openOpportunity(null)} />;
}

export interface OpportunityCardProps {
  alert: OpportunityAlert;
  /** The last trade now; null until the feed answers (no order without it). */
  price: number | null;
  /** The market's clock, epoch ms. */
  now: number | null;
  /** Whether the stock can be traded now, the server's answer; null when not known. */
  check?: TradeCheck | null;
  /** The kind's record; null while loading, "none" when the scorecard has none for it. */
  evidence: SetupEvidence | "none" | null;
  trading: Pick<ChartTrading, "state" | "onPlace"> | null;
  onDone: () => void;
}

/**
 * One alert as one sized practice trade (owner, 2026-12-26): its record after costs first, then
 * the plan that record was measured on, sized to 2% of the account. The verdict stands where a
 * recommendation would, and a losing record does not lock the button: this is practice money, and
 * trying a losing setup is how it is learned. What blocks the order is only what would make it a
 * different trade: no live price, a finished day, a position already open.
 */
export function OpportunityCard({ alert: fired, price, now, check = null, evidence, trading, onDone }: OpportunityCardProps) {
  const state = trading?.state ?? null;
  // The spread now, not the one it fired with, is what the order pays.
  const alert = useMemo(() => (check?.spreadBp == null ? fired : { ...fired, spreadBp: check.spreadBp }), [fired, check]);
  const at = price ?? (alert.past ? alert.price : null);
  const plan = useMemo(() => planFor(alert, at, state), [alert, at, state]);
  const late = alert.past ? null : lateNote(alert, now, price);
  const blocked = orderBlocked(alert, price, state);
  const waits = price !== null && planPrice(alert, price) !== price;
  const warnings = tradeWarnings(check, plan?.qty ?? null);
  // One press, one order: the button stays off while the card animates out.
  const sent = useRef(false);

  const place = () => {
    if (!plan || !trading || blocked || sent.current) return;
    sent.current = true;
    trading.onPlace({ clientOrderId: crypto.randomUUID(), ...opportunityOrder(alert.symbol, plan, brokerOf(state) === "alpaca_paper", waits) });
    showToast(`Practice order sent: ${formatSize(plan.qty)} ${alert.symbol}`);
    onDone();
  };

  return (
    <>
      <header className="flex items-center gap-2 px-4 pt-4">
        <DialogTitle className="not-sr-only m-0 font-mono text-lg font-bold">{alert.symbol}</DialogTitle>
        <span className="font-mono text-sm text-muted-foreground tabular-nums">{at === null ? "—" : `$${formatPrice(at)}`}</span>
        <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="ml-auto pointer-coarse:size-11" />}>
          <Icon name="clear" />
        </DialogClose>
      </header>
      <ScrollArea className="flex min-h-0 flex-1 flex-col" viewportClassName="flex flex-col gap-4 px-4 pt-3 pb-4">
        <section aria-label="Record" className="flex flex-col gap-2 rounded-lg bg-bg-row p-3">
          <h3 className="m-0 text-xs font-medium text-muted-foreground">{recordTitle(alert.kind)}</h3>
          {evidence === null ? <p className="m-0 h-12 text-xs text-text-faint">Loading the record…</p> : evidence === "none" ? <p className="m-0 text-xs text-text-faint">No record yet for this alert, so nothing says it works.</p> : <SetupRecord e={evidence} />}
        </section>
        {late && <p className="m-0 text-xs text-warning">{late}</p>}
        {warnings.length > 0 && (
          <ul aria-label="Before you trade" className="m-0 flex list-none flex-col gap-1 rounded-lg bg-warning-bg p-3 text-xs text-warning">
            {warnings.map((w) => (
              <li key={w}>{w}</li>
            ))}
          </ul>
        )}
        {plan && state && <Plan plan={plan} balance={accountBalance(state.account)} spreadBp={alert.spreadBp} />}
        <div className="flex flex-col gap-2">
          <Button className="h-9 w-full pointer-coarse:h-11" disabled={blocked !== null} onClick={place}>
            Place practice order
          </Button>
          <div className="flex items-start justify-between gap-3">
            <p className="m-0 text-[11px] text-text-faint" aria-live="polite">
              {blocked ?? `Neither price in ${TESTED_PLAN.windowMin} minutes? The tested trade sells then; that part is yours.`}
            </p>
            {trading && <AccountBadge state={state} />}
          </div>
        </div>
      </ScrollArea>
    </>
  );
}

/** Stop, price and target on one bar to scale, then what the trade costs. */
function Plan({ plan, balance, spreadBp }: { plan: OpportunityPlan; balance: number; spreadBp: number | null }) {
  const spread = spreadView(spreadBp ?? undefined);
  return (
    <section aria-label="Trade plan" className="flex flex-col gap-3">
      <div className="grid grid-cols-[1fr_2fr] gap-0.5" role="img" aria-label={`Sell at $${formatPrice(plan.stop)} for a loss of ${money(plan.loss)}, or at $${formatPrice(plan.target)} for a gain of ${money(plan.gain)}`}>
        <span className="text-sm font-semibold text-critical tabular-nums">−{money(plan.loss)}</span>
        <span className="text-right text-sm font-semibold text-good tabular-nums">+{money(plan.gain)}</span>
        <span className="h-2 rounded-l-full bg-critical" />
        <span className="h-2 rounded-r-full bg-good" />
        <span className="flex flex-col pt-1 text-[11px] text-text-faint">
          Stop <span className="font-mono text-muted-foreground tabular-nums">${formatPrice(plan.stop)}</span>
        </span>
        <span className="flex flex-col pt-1 text-right text-[11px] text-text-faint">
          Target <span className="font-mono text-muted-foreground tabular-nums">${formatPrice(plan.target)}</span>
        </span>
      </div>
      <dl className="m-0 grid grid-cols-3 gap-2">
        <Stat label="Shares" value={formatSize(plan.qty)} />
        <Stat label={`Of ${money(balance).replace(/\.00$/, "")}`} value={money(plan.spend)} />
        <Stat label="Spread cost" value={plan.spreadCost === null ? "Unknown" : money(plan.spreadCost)} tone={spread?.band === "danger" ? "text-critical" : spread?.band === "warning" ? "text-warning" : undefined} />
      </dl>
    </section>
  );
}

function Stat({ label, value, tone }: { label: string; value: string; tone?: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <dt className="truncate text-[11px] text-text-faint">{label}</dt>
      <dd className={`m-0 truncate font-mono text-[13px] font-medium tabular-nums ${tone ?? ""}`}>{value}</dd>
    </div>
  );
}
