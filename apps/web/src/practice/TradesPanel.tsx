import { formatSize, formatEtDate, formatEtTime, formatPrice, type PaperTrade, type PaperTrades } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { cn, ScrollArea } from "@stockwatcher/chart-web/ui";
import { memo, type ReactNode } from "react";
import { useTickerPress } from "../lib/useTickerPress.ts";
import { money } from "@stockwatcher/app-state";
import { PanelGrip } from "../dashboard/PanelGrip.tsx";

/** The wide row's columns: when, stock, side, shares, entry, exit, result. */
const COLUMNS = "@[34rem]/trades:grid-cols-[6.5rem_minmax(3.5rem,1fr)_3rem_minmax(3rem,1fr)_minmax(3.5rem,1fr)_minmax(3.5rem,1fr)_minmax(5rem,1.2fr)] @[34rem]/trades:gap-x-3";
const HEADS = ["Time", "Stock", "Side", "Shares", "Entry", "Exit", "Result"] as const;
/** Where the columns turn from text to figures, which line up on the right. */
const FIRST_FIGURE = 3;

const tone = (v: number) => (v > 0 ? "text-good" : v < 0 ? "text-critical" : "text-muted-foreground");

/** Nothing traded yet, or everything cleared. */
const NONE: Pick<PaperTrades, "totals" | "trades"> = { totals: { trades: 0, wins: 0, losses: 0, result: 0 }, trades: [] };

/**
 * The past practice trades, newest first, with their totals (owner, 2026-12-26: "a table of the
 * different trades placed in the past"). They are the server's (crates/server/src/trade_log.rs,
 * the last 500), so they stay when a seek, a day switch or a restart empties the practice account.
 * Laid out by its own width (`@container/trades`): a table where it fits, two lines a trade where
 * it does not. Rows off screen are not laid out (`content-visibility`). Pressing one loads its
 * ticker into the selected chart.
 */
export function TradesPanelView({ data, onPick, options }: { data: PaperTrades | null; onPick: (symbol: string) => void; options?: ReactNode }) {
  if (!data && !options) return null;
  const { totals, trades } = data ?? NONE;
  const decided = totals.wins + totals.losses;
  const won = decided > 0 ? Math.round((totals.wins / decided) * 100) : null;
  return (
    <aside aria-labelledby="trades-title" data-panel="trades" className="@container/trades flex h-full min-h-0 min-w-0 flex-col gap-2 rounded-xl bg-card p-2.5">
      <div data-panel-header className="relative flex min-w-0 items-center gap-2 px-1">
        <PanelGrip />
        <Icon name="trades" className="size-4 shrink-0 text-muted-foreground" />
        <h2 id="trades-title" className="panel-title shrink-0">
          Trades
        </h2>
        <span className="min-w-0 truncate font-mono text-[11px] text-text-faint tabular-nums">
          {formatSize(totals.trades)}
          {won !== null && ` · ${won}% won`}
        </span>
        <span className={cn("ml-auto shrink-0 font-mono text-[13px] tabular-nums", tone(totals.result))} aria-label={`Total ${money(totals.result)}`}>
          {money(totals.result)}
        </span>
        {options}
      </div>
      {trades.length === 0 && <p className="m-0 px-2 py-1 text-xs text-text-faint">No trades yet</p>}
      <div aria-hidden className={cn(trades.length === 0 && "@[34rem]/trades:hidden!", "hidden px-2 text-[11px] text-text-faint @[34rem]/trades:grid", COLUMNS)}>
        {HEADS.map((h, i) => (
          <span key={h} className={cn("truncate", i >= FIRST_FIGURE && "text-right")}>
            {h}
          </span>
        ))}
      </div>
      <ScrollArea className="min-h-0 flex-1" viewportClassName="h-full">
        <ul aria-label="Past trades" className="m-0 flex list-none flex-col gap-1 p-0">
          {trades.map((t) => (
            <li key={t.id} className="[contain-intrinsic-size:auto_3rem] [content-visibility:auto] @[34rem]/trades:[contain-intrinsic-size:auto_2rem]">
              <TradeRow trade={t} onPick={onPick} />
            </li>
          ))}
        </ul>
      </ScrollArea>
    </aside>
  );
}

const TradeRow = memo(function TradeRow({ trade: t, onPick }: { trade: PaperTrade; onPick: (symbol: string) => void }) {
  const press = useTickerPress(t.symbol, () => onPick(t.symbol));
  const side = t.side === "buy" ? "Long" : "Short";
  const when = `${formatEtDate(t.closedAt)} ${formatEtTime(t.closedAt)}`;
  const shares = formatSize(t.qty);
  const [entry, exit] = [formatPrice(t.entry), formatPrice(t.exit)];
  return (
    <button
      type="button"
      {...press}
      data-trade={t.id}
      aria-label={`${when}, ${t.symbol}, ${side.toLowerCase()} ${shares} shares, in at ${entry}, out at ${exit}, ${money(t.result)}. Load into the selected chart`}
      className={cn(
        // Narrow: ticker, side and shares over the time, the result over the prices. Wide: both
        // groups dissolve (`contents`) and every figure takes its own column.
        "grid w-full min-w-0 cursor-pointer touch-manipulation grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-3 gap-y-0.5 rounded-lg bg-bg-row px-2 py-1.5 text-left font-mono text-xs text-muted-foreground tabular-nums outline-none select-none transition-colors hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset pointer-coarse:min-h-11 pointer-coarse:items-center",
        COLUMNS,
      )}
    >
      <span className="flex min-w-0 items-baseline gap-2 @[34rem]/trades:contents">
        <span className="truncate text-[13px] font-semibold text-foreground @[34rem]/trades:order-2">{t.symbol}</span>
        <span className="@[34rem]/trades:order-3">{side}</span>
        <span className="truncate @[34rem]/trades:order-4 @[34rem]/trades:text-right">{shares}</span>
      </span>
      <span className={cn("text-right text-[13px] @[34rem]/trades:order-7", tone(t.result))}>{money(t.result)}</span>
      <span className="truncate text-text-faint @[34rem]/trades:order-1">{when}</span>
      <span className="flex justify-end gap-1 @[34rem]/trades:contents">
        <span className="@[34rem]/trades:order-5 @[34rem]/trades:text-right">{entry}</span>
        <span className="text-text-faint @[34rem]/trades:hidden">→</span>
        <span className="@[34rem]/trades:order-6 @[34rem]/trades:text-right">{exit}</span>
      </span>
    </button>
  );
});
