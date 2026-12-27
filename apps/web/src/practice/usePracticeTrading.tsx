import { money, practiceOrder, practiceQuestion, practiceSize, type PracticeOrder } from "@stockwatcher/app-state";
import { formatPrice, formatSize } from "@stockwatcher/chart-core";
import type { ChartTrading } from "@stockwatcher/chart-web";
import { Button, cn, Dialog, DialogContent, DialogTitle } from "@stockwatcher/chart-web/ui";
import { useMemo, useState, type ReactNode } from "react";
import { useApp } from "../state/store.ts";

interface Asked {
  order: PracticeOrder;
  last: () => number | null;
}

/**
 * The practice page's trading with the Trades options applied (owner, 2026-12-27): the size a new
 * order starts from, its stop and target, and the question before it is sent. An order that brings
 * its own exits (the position tool) keeps them, and one that closes a position gets none.
 * Off the replay market it hands `trading` back untouched, so live orders never change.
 */
export function usePracticeTrading(trading: ChartTrading | null, on: boolean): { trading: ChartTrading | null; confirm: ReactNode } {
  const options = useApp((s) => s.practiceTrading);
  const cash = useApp((s) => s.simulatorCash);
  const [asked, setAsked] = useState<Asked | null>(null);
  const state = trading?.state ?? null;
  const wrapped = useMemo<ChartTrading | null>(() => {
    if (!trading || !on) return trading;
    return {
      ...trading,
      sizeFor: (symbol, side, price) => practiceSize(options, trading.state, cash, symbol, side, price),
      onPlace: (order, last = () => null) => {
        if (options.confirm) setAsked({ order, last });
        else trading.onPlace(practiceOrder(options, order, last(), trading.state));
      },
    };
  }, [trading, on, options, cash]);

  const send = () => {
    if (asked && trading) trading.onPlace(practiceOrder(options, asked.order, asked.last(), state));
    setAsked(null);
  };
  const confirm = on && (
    <Dialog open={asked !== null} onOpenChange={(open) => !open && setAsked(null)}>
      <DialogContent className="max-w-xs gap-4 p-5">{asked && <Question order={practiceOrder(options, asked.order, asked.last(), state)} last={asked.last()} onSend={send} onCancel={() => setAsked(null)} />}</DialogContent>
    </Dialog>
  );
  return { trading: wrapped, confirm };
}

function Question({ order: o, last, onSend, onCancel }: { order: PracticeOrder; last: number | null; onSend: () => void; onCancel: () => void }) {
  const verb = o.side === "buy" ? "Buy" : "Sell";
  const { entry, cost, target, stop } = practiceQuestion(o, last);
  const exit = (name: string, amount: number | null, price: number | undefined, tone: string) =>
    amount !== null &&
    price !== undefined && (
      <div className={cn("flex flex-1 flex-col rounded-lg px-3 py-2", tone)}>
        <span className="text-xs">{name}</span>
        <span className="font-semibold tabular-nums">{money(amount)}</span>
        <span className="text-xs tabular-nums opacity-80">${formatPrice(price)}</span>
      </div>
    );
  return (
    <>
      <div className="flex flex-col gap-1">
        <DialogTitle className="not-sr-only m-0 text-lg font-semibold">
          {verb} {formatSize(o.qty)} {o.symbol}?
        </DialogTitle>
        <p className="m-0 text-sm text-muted-foreground tabular-nums">
          {o.orderType === "market" ? "Now" : `${o.orderType === "limit" ? "Limit" : "Stop"} $${formatPrice(entry ?? 0)}`}
          {cost !== null && ` · about $${cost.toLocaleString("en-US", { maximumFractionDigits: 2 })}`}
        </p>
      </div>
      {o.bracket && (
        <div className="flex gap-2">
          {exit("Target", target, o.bracket.takeProfit, "bg-good-bg text-good")}
          {exit("Stop", stop, o.bracket.stopLoss, "bg-critical-bg text-critical")}
        </div>
      )}
      <div className="grid grid-cols-2 gap-2">
        <Button variant="secondary" className="h-10 pointer-coarse:h-11" onClick={onCancel}>
          Cancel
        </Button>
        <Button className="h-10 pointer-coarse:h-11" onClick={onSend} autoFocus>
          {verb}
        </Button>
      </div>
    </>
  );
}
