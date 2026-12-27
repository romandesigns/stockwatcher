import { closingShares, practiceExits, practiceShares, type PracticeMoney, type PracticeTrading } from "@stockwatcher/app-state";
import { formatPrice, formatSize, type OrderPlace, type PaperState } from "@stockwatcher/chart-core";
import type { ChartTrading } from "@stockwatcher/chart-web";
import { Button, cn, Dialog, DialogContent, DialogTitle } from "@stockwatcher/chart-web/ui";
import { accountBalance } from "@stockwatcher/shared";
import { useMemo, useState, type ReactNode } from "react";
import { useApp } from "../state/store.ts";
import { money } from "./money.ts";

type Order = Omit<OrderPlace, "type">;
interface Asked {
  order: Order;
  last: () => number | null;
}

export function practiceMoney(state: PaperState | null, cash: number): PracticeMoney {
  const balance = state ? accountBalance(state.account) : cash;
  return { balance, buyingPower: state?.account.buyingPower ?? balance };
}

const held = (state: PaperState | null, symbol: string) => state?.positions.find((p) => p.symbol === symbol)?.qty ?? 0;

/** The order as it goes out. Worked out when it is sent: the price moves while the question is open. */
function complete(t: PracticeTrading, order: Order, last: number | null, state: PaperState | null): Order {
  const entry = order.limitPrice ?? order.stopPrice ?? last;
  if (order.bracket || entry === null || closingShares(order.side, held(state, order.symbol)) > 0) return order;
  const bracket = practiceExits(t, order.side, entry);
  return bracket ? { ...order, bracket } : order;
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
      sizeFor: (symbol, side, price) => closingShares(side, held(trading.state, symbol)) || practiceShares(options, price ?? 0, practiceMoney(trading.state, cash)),
      onPlace: (order, last = () => null) => {
        if (options.confirm) setAsked({ order, last });
        else trading.onPlace(complete(options, order, last(), trading.state));
      },
    };
  }, [trading, on, options, cash]);

  const send = () => {
    if (asked && trading) trading.onPlace(complete(options, asked.order, asked.last(), state));
    setAsked(null);
  };
  const confirm = on && (
    <Dialog open={asked !== null} onOpenChange={(open) => !open && setAsked(null)}>
      <DialogContent className="max-w-xs gap-4 p-5">{asked && <Question order={complete(options, asked.order, asked.last(), state)} last={asked.last()} onSend={send} onCancel={() => setAsked(null)} />}</DialogContent>
    </Dialog>
  );
  return { trading: wrapped, confirm };
}

function Question({ order: o, last, onSend, onCancel }: { order: Order; last: number | null; onSend: () => void; onCancel: () => void }) {
  const verb = o.side === "buy" ? "Buy" : "Sell";
  const entry = o.limitPrice ?? o.stopPrice ?? last;
  const exit = (name: string, price: number | undefined, tone: string) =>
    price !== undefined &&
    entry !== null && (
      <div className={cn("flex flex-1 flex-col rounded-lg px-3 py-2", tone)}>
        <span className="text-xs">{name}</span>
        <span className="font-semibold tabular-nums">{money((price - entry) * o.qty * (o.side === "buy" ? 1 : -1))}</span>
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
          {entry !== null && ` · about $${(entry * o.qty).toLocaleString("en-US", { maximumFractionDigits: 2 })}`}
        </p>
      </div>
      {o.bracket && (
        <div className="flex gap-2">
          {exit("Target", o.bracket.takeProfit, "bg-good-bg text-good")}
          {exit("Stop", o.bracket.stopLoss, "bg-critical-bg text-critical")}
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
