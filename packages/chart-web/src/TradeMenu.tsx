import { formatPrice, formatSize, orderTypeAt, priceDecimals, TRADE_SIZES, type OrderSide, type PaperState } from "@stockwatcher/chart-core";
import { AccountBadge } from "./AccountBadge.tsx";
import { useMemo, type RefObject } from "react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
} from "./ui/dropdown-menu.tsx";
import { cn } from "./ui/utils.ts";

/** chart-core's one list (the size syncs across devices, so the phone's sheet offers the same). */
export const TRADE_MENU_SIZES = TRADE_SIZES;

export interface TradeMenuProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Viewport (client) px: exactly where the right-click happened. */
  anchor: { x: number; y: number } | null;
  symbol: string;
  /** The price under the cursor, already on the tick grid. */
  price: number;
  /** Last trade, which decides limit vs stop for each side. */
  last: number | null;
  /** The size picked; null while each side uses its own (`sizeFor`). */
  qty: number | null;
  onQtyChange: (qty: number | null) => void;
  /** Each side's size at a price, for a host with sizes of its own: adds "Auto" to the sizes. */
  sizeFor?: (side: OrderSide, price: number | null) => number;
  /** Place at once: a resting order at `price`, or market when type is "market". */
  onOrder: (side: OrderSide, type: "limit" | "stop" | "market") => void;
  /** Open the full order ticket at `price`. */
  onTicket: () => void;
  /** Drop a long or short position plan with its entry at this point. */
  onPosition: (kind: "long" | "short") => void;
  /** The account's state, for its badge. */
  account?: PaperState | null;
  finalFocus?: RefObject<HTMLElement | null>;
}

const SIZE_CHIP = "justify-center rounded-md bg-bg-row py-1 pr-1.5 pl-1.5 font-mono text-xs data-highlighted:bg-bg-raised [&_[data-slot=dropdown-menu-radio-item-indicator]]:hidden";
const TYPE_LABEL = { limit: "limit", stop: "stop", market: "market" } as const;

/**
 * The right-click trade menu (owner, 2026-10-17: practise by right-clicking
 * the chart). It opens exactly where the click was, with the price at that
 * height. One click places a simulated order at that price: the resting
 * order it means for each side (below the market a buy limit or a sell
 * stop, above it a sell limit or a buy stop, Robinhood Legend's rule), or a
 * market order; the share size is picked once and remembered. It also
 * opens the full ticket, or drops a position plan, at the same point.
 */
export function TradeMenu({ open, onOpenChange, anchor, symbol, price, last, qty, onQtyChange, onOrder, onTicket, onPosition, finalFocus, account, sizeFor }: TradeMenuProps) {
  const virtual = useMemo(() => {
    if (!anchor) return null;
    const { x, y } = anchor;
    return { getBoundingClientRect: () => DOMRect.fromRect({ x, y, width: 0, height: 0 }) };
  }, [anchor]);
  const buyType = last === null ? "limit" : orderTypeAt("buy", price, last);
  const sellType = last === null ? "limit" : orderTypeAt("sell", price, last);
  const size = (side: OrderSide, at: number | null) => formatSize(qty ?? sizeFor?.(side, at) ?? TRADE_MENU_SIZES[0]);
  const p = formatPrice(price);
  const vs = last === null ? null : price < last ? "below" : price > last ? "above" : "at";

  return (
    <DropdownMenu open={open && virtual !== null} onOpenChange={(o) => onOpenChange(o)}>
      <DropdownMenuContent anchor={virtual} side="bottom" align="start" sideOffset={2} finalFocus={finalFocus} aria-label={`Trade ${symbol} at ${p}`} className="w-64 p-1.5">
        {/* Same header as the phone's quick-trade sheet and the order ticket. */}
        <div className="flex items-center gap-1.5 px-1.5 pt-1 pb-1.5">
          <span className="text-[13px] font-semibold">Trade {symbol}</span>
          <span className="rounded bg-background px-1.5 py-0.5 font-mono text-[11px]">{p}</span>
          <AccountBadge state={account} className="ml-auto" />
        </div>
        {vs && (
          <p className="m-0 px-1.5 pb-1.5 text-[11px] text-text-faint">
            {vs === "at" ? "At the last trade" : `${formatPrice(Math.abs(price - (last ?? price)), priceDecimals(price))} ${vs} the last trade`}
          </p>
        )}
        {/* Size first: it is what the items below place. */}
        <DropdownMenuRadioGroup value={qty === null ? "auto" : String(qty)} onValueChange={(v) => onQtyChange(v === "auto" ? null : Number(v))}>
          <DropdownMenuLabel className="px-1.5 pt-1 pb-1 text-[11px] font-medium text-muted-foreground">Shares</DropdownMenuLabel>
          <div className={cn("grid gap-1 px-1 pb-1", sizeFor ? "grid-cols-4" : "grid-cols-3")}>
            {sizeFor && (
              <DropdownMenuRadioItem value="auto" closeOnClick={false} className={cn(SIZE_CHIP, "font-sans", qty === null && "bg-bg-raised text-foreground")}>
                Auto
              </DropdownMenuRadioItem>
            )}
            {TRADE_MENU_SIZES.map((n) => (
              <DropdownMenuRadioItem
                key={n}
                value={String(n)}
                closeOnClick={false}
                className={cn(SIZE_CHIP, qty === n && "bg-bg-raised text-foreground")}
              >
                {formatSize(n)}
              </DropdownMenuRadioItem>
            ))}
          </div>
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuGroup>
          <DropdownMenuItem onClick={() => onOrder("buy", buyType)} className="gap-2">
            <span aria-hidden="true" className="size-2 rounded-full bg-good" />
            <span>
              Buy {TYPE_LABEL[buyType]} <span className="font-mono">{size("buy", price)}</span> @ <span className="font-mono">{p}</span>
            </span>
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onOrder("sell", sellType)} className="gap-2">
            <span aria-hidden="true" className="size-2 rounded-full bg-critical" />
            <span>
              Sell {TYPE_LABEL[sellType]} <span className="font-mono">{size("sell", price)}</span> @ <span className="font-mono">{p}</span>
            </span>
          </DropdownMenuItem>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuGroup>
          <DropdownMenuItem onClick={() => onOrder("buy", "market")} className="text-muted-foreground">
            Buy <span className="font-mono">{size("buy", last)}</span> at market
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onOrder("sell", "market")} className="text-muted-foreground">
            Sell <span className="font-mono">{size("sell", last)}</span> at market
          </DropdownMenuItem>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuGroup>
          <DropdownMenuItem onClick={onTicket}>Order ticket at {p}…</DropdownMenuItem>
          <DropdownMenuItem onClick={() => onPosition("long")}>
            Long position here
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onPosition("short")}>
            Short position here
          </DropdownMenuItem>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
