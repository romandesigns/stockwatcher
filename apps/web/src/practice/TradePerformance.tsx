import { inPeriod, money, ofOutcome, performanceOf, PERIODS, totalOf, type Bar, type Outcome, type Performance, type Period } from "@stockwatcher/app-state";
import { formatEtDate, formatEtTime, formatPrice, formatSize, type IconName, type PaperTrade, type PaperTrades } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { Button, cn, Dialog, DialogClose, DialogContent, DialogTitle, ScrollArea, Tip, ToggleGroup, ToggleGroupItem } from "@stockwatcher/chart-web/ui";
import { useMemo, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";

const tone = (v: number) => (v > 0 ? "text-good" : v < 0 ? "text-critical" : "text-muted-foreground");
const count = (n: number) => `${formatSize(n)} trade${n === 1 ? "" : "s"}`;

/**
 * How the past practice trades went (owner, 2026-12-27; mock-up
 * https://claude.ai/artifact/RcrbWf2roifgemfTRpETvi): the button on the Trades panel's header and
 * the window it opens. The history keeps one height and scrolls inside, so the window is the same
 * size for three trades or five hundred, whatever is filtered.
 */
export function TradePerformance({ past }: { past: PaperTrades | null }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Tip label="Performance">
        <Button variant="ghost" size="icon" aria-label="Performance" aria-haspopup="dialog" onClick={() => setOpen(true)} className="shrink-0 text-muted-foreground">
          <Icon name="performance" />
        </Button>
      </Tip>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="@container/perf flex max-h-[calc(100dvh-2rem)] max-w-5xl flex-col gap-0 overflow-hidden p-0">
          <PerformanceBody trades={past?.trades ?? NONE} />
        </DialogContent>
      </Dialog>
    </>
  );
}
const NONE: readonly PaperTrade[] = [];
const PAD = "px-5 @max-[27rem]/perf:px-3.5";

export function PerformanceBody({ trades }: { trades: readonly PaperTrade[] }) {
  const [period, setPeriod] = useState<Period>("all");
  const [symbol, setSymbol] = useState<string | null>(null);
  const [now] = useState(Date.now);
  const list = useMemo(() => inPeriod(trades, period, now), [trades, period, now]);
  const p = useMemo(() => performanceOf(list), [list]);
  // A stock picked in another period may have no trade in this one.
  const picked = symbol !== null && p.stocks.some((s) => s.symbol === symbol) ? symbol : null;
  return (
    <>
      <div className={cn("flex flex-wrap items-center gap-x-3 gap-y-1 pt-4 pb-3", PAD)}>
        <DialogTitle className="not-sr-only m-0 flex-1 text-base font-semibold">Performance</DialogTitle>
        <Choice label="Trades counted" value={period} options={PERIODS} onPick={setPeriod} className="@max-[34rem]/perf:order-3 @max-[34rem]/perf:w-full" />
        <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="text-muted-foreground" />}>
          <Icon name="clear" />
        </DialogClose>
      </div>
      <ScrollArea className="min-h-0 flex-1" viewportClassName={cn("flex flex-col gap-6 pb-5", PAD)}>
        {list.length === 0 ? (
          <p className="m-0 grid min-h-48 place-items-center text-sm text-text-faint">{period === "week" && trades.length > 0 ? "No trades this week" : "No trades yet"}</p>
        ) : (
          <>
            <div className="grid gap-5 @3xl/perf:grid-cols-[16rem_minmax(0,1fr)] @3xl/perf:items-center @3xl/perf:gap-9">
              <Result p={p} />
              <Plot name="Running result" bars={p.curve} read={(b) => `${b.label} · ${money(b.value)}`} on="edges">
                {(at) => <Curve bars={p.curve} at={at} />}
              </Plot>
            </div>
            <div className="grid grid-cols-2 gap-2.5 @2xl/perf:grid-cols-4">
              <Tile icon="averageWin" label="Average win" value={p.averageWin} />
              <Tile icon="averageLoss" label="Average loss" value={p.averageLoss} />
              <Tile icon="bestTrade" label="Best trade" value={p.best} />
              <Tile icon="worstTrade" label="Worst trade" value={p.worst} />
            </div>
            <div className="grid gap-x-8 gap-y-6 @2xl/perf:grid-cols-2 @4xl/perf:grid-cols-3">
              <Plot name="By day" bars={p.days} read={(b) => `${b.label} · ${money(b.value)}`}>
                {(at) => <Bars bars={p.days} at={at} signed />}
              </Plot>
              <Plot name="Trades by hour" bars={p.hours} read={(b) => `${b.label} · ${count(b.value)}`}>
                {(at) => <Bars bars={p.hours} at={at} />}
              </Plot>
              <Stocks p={p} picked={picked} onPick={(s) => setSymbol(s === picked ? null : s)} />
            </div>
            <History trades={list} symbol={picked} onClear={() => setSymbol(null)} />
          </>
        )}
      </ScrollArea>
    </>
  );
}

export function Choice<T extends string>({ label, value, options, onPick, className }: { label: string; value: T; options: readonly (readonly [T, string])[]; onPick: (v: T) => void; className?: string }) {
  return (
    <ToggleGroup aria-label={label} size="sm" spacing={0.5} variant="segmented" className={cn("bg-background p-0.5", className)} value={[value]} onValueChange={(v) => v[0] && onPick(v[0] as T)}>
      {options.map(([id, text]) => (
        <ToggleGroupItem key={id} value={id} className="h-8 flex-auto px-2.5 text-[13px] whitespace-nowrap @max-[22rem]/perf:px-1.5 pointer-coarse:h-11">
          {text}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}

export const Title = ({ children }: { children: ReactNode }) => <h3 className="m-0 text-sm font-semibold">{children}</h3>;

function Result({ p }: { p: Performance }) {
  return (
    <section aria-label="Result">
      <p className="m-0 text-sm font-medium text-muted-foreground">Result</p>
      <p className={cn("m-0 truncate text-[2.6rem] leading-tight font-bold tracking-tight tabular-nums", tone(p.total))}>{money(p.total)}</p>
      <p className="m-0 mt-3 mb-1.5 flex justify-between gap-2 text-sm font-medium">
        <span>{p.rate ?? 0}% won</span>
        <span className="text-muted-foreground tabular-nums">
          {p.won} won · {p.lost} lost
        </span>
      </p>
      <div aria-hidden className="flex h-3 gap-0.5 overflow-hidden rounded bg-bg-raised">
        <span className="rounded bg-good transition-[flex-grow] duration-300 motion-reduce:transition-none" style={{ flexGrow: p.won }} />
        <span className="rounded bg-critical transition-[flex-grow] duration-300 motion-reduce:transition-none" style={{ flexGrow: p.lost }} />
      </div>
    </section>
  );
}

function Tile({ icon, label, value }: { icon: IconName; label: string; value: number }) {
  return (
    <div className="flex min-w-0 items-center gap-3 rounded-xl bg-bg-row px-3 py-3 @max-[27rem]/perf:gap-2 @max-[27rem]/perf:px-2.5 @max-[20rem]/perf:px-2">
      <span aria-hidden className={cn("grid size-10 shrink-0 place-items-center rounded-xl bg-bg-raised [&_svg]:size-5 @max-[27rem]/perf:size-8 @max-[27rem]/perf:rounded-lg @max-[20rem]/perf:size-7", tone(value))}>
        <Icon name={icon} />
      </span>
      <p className="m-0 flex min-w-0 flex-col text-[13px] leading-snug text-muted-foreground @max-[20rem]/perf:text-xs">
        <span className="truncate">{label}</span>
        <span className="truncate text-[17px] font-semibold text-foreground tabular-nums @max-[27rem]/perf:text-[15px]">{money(value)}</span>
      </p>
    </div>
  );
}

/** A chart with its title, and beside it what the bar or point under the pointer (or the arrow keys) says. */
export function Plot({ name, bars, read, on = "slots", children }: { name: string; bars: readonly Bar[]; read: (b: Bar) => string; on?: "slots" | "edges"; children: (at: number | null) => ReactNode }) {
  const [at, setAt] = useState<number | null>(null);
  const n = bars.length;
  const shown = at !== null && at < n ? at : null;
  const point = (e: PointerEvent<HTMLDivElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const f = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    setAt(on === "edges" ? Math.round(f * (n - 1)) : Math.min(n - 1, Math.floor(f * n)));
  };
  const key = (e: KeyboardEvent) => {
    const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (by === 0) return;
    e.preventDefault();
    setAt(Math.min(n - 1, Math.max(0, (shown ?? (by > 0 ? -1 : n)) + by)));
  };
  const last = bars[n - 1];
  return (
    <section aria-label={name} className="min-w-0">
      <div className="mb-2 flex items-baseline justify-between gap-3">
        <Title>{name}</Title>
        <output className="min-w-0 truncate text-[13px] text-muted-foreground tabular-nums">{shown !== null && read(bars[shown]!)}</output>
      </div>
      <div
        role="img"
        tabIndex={0}
        aria-label={`${name}: ${n > 24 && last ? `${n} values, last ${read(last)}` : bars.map(read).join(", ")}`}
        className="cursor-crosshair touch-pan-y rounded-lg outline-none focus-visible:ring-2 focus-visible:ring-ring/60"
        onPointerMove={point}
        onPointerDown={point}
        onPointerLeave={(e) => e.pointerType === "mouse" && setAt(null)}
        onBlur={() => setAt(null)}
        onKeyDown={key}
      >
        {children(shown)}
      </div>
    </section>
  );
}

/** The running result as a line over its area, zero dashed. Drawn in a 100 × 100 box stretched to fit, so it needs no measuring; the marks that must stay round are HTML. */
export function Curve({ bars, at }: { bars: readonly Bar[]; at: number | null }) {
  const values = bars.map((b) => b.value);
  const [low, high] = [Math.min(...values), Math.max(...values)];
  const x = (i: number) => (i / Math.max(1, bars.length - 1)) * 100;
  const y = (v: number) => 6 + ((high - v) / (high - low || 1)) * 88;
  const line = values.map((v, i) => `${x(i).toFixed(2)} ${y(v).toFixed(2)}`).join("L");
  const mark = at ?? bars.length - 1;
  return (
    <div className="relative h-52 @max-[34rem]/perf:h-40">
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden className="absolute inset-0 size-full overflow-visible fill-none [&_*]:[vector-effect:non-scaling-stroke]">
        <path d={`M${line}L100 100L0 100Z`} className="fill-primary/10" />
        <path d={`M0 ${y(0)}H100`} className="stroke-text-faint/60 [stroke-dasharray:3_5]" />
        <path d={`M${line}`} className="stroke-primary stroke-2 [stroke-linejoin:round]" />
        {at !== null && <path d={`M${x(at)} 0V100`} className="stroke-muted-foreground/50" />}
      </svg>
      {/* The line always starts at zero, so the label sits at its end, unless the line ends there too. */}
      {Math.abs(y(values.at(-1)!) - y(0)) > 14 && (
        <span aria-hidden className={cn("absolute right-0 text-[11px] text-text-faint", y(0) > 50 ? "-translate-y-[1.15rem]" : "translate-y-0.5")} style={{ top: `${y(0)}%` }}>
          $0
        </span>
      )}
      <span aria-hidden className="absolute size-2.5 -translate-1/2 rounded-full bg-primary ring-2 ring-card" style={{ left: `${x(mark)}%`, top: `${y(values[mark]!)}%` }} />
    </div>
  );
}

/** One bar a value, from a zero line. `signed`: gains green above it, losses red below; else plain counts. */
function Bars({ bars, at, signed = false }: { bars: readonly Bar[]; at: number | null; signed?: boolean }) {
  const high = Math.max(0, ...bars.map((b) => b.value));
  const low = Math.min(0, ...bars.map((b) => b.value));
  const span = high - low || 1;
  const zero = (high / span) * 100;
  // About as many labels as fit, always the first.
  const every = Math.ceil(bars.length / (signed ? 5 : 8));
  return (
    <div>
      <div className="relative flex h-44 @max-[34rem]/perf:h-36">
        <span aria-hidden className="absolute inset-x-0 h-px bg-text-faint/40" style={{ top: `${zero}%` }} />
        {bars.map((b, i) => (
          <span key={b.label + i} className="relative flex-1">
            <span
              className={cn("absolute left-1/2 w-[max(2px,min(1.9rem,78%))] -translate-x-1/2 transition-opacity motion-reduce:transition-none", b.value < 0 ? "rounded-b bg-critical" : signed ? "rounded-t bg-good" : "rounded-t bg-muted-foreground/70", at !== null && at !== i && "opacity-40")}
              style={{ top: `${((high - Math.max(b.value, 0)) / span) * 100}%`, height: b.value === 0 ? 0 : `max(3px, ${(Math.abs(b.value) / span) * 100}%)` }}
            />
          </span>
        ))}
      </div>
      <div aria-hidden className="mt-1.5 flex h-4 text-[11px] text-text-faint tabular-nums">
        {bars.map((b, i) => (
          <span key={b.label + i} className="relative flex-1">
            {i % every === 0 && <span className={cn("absolute whitespace-nowrap", every === 1 ? "left-1/2 -translate-x-1/2" : "left-0")}>{b.label}</span>}
          </span>
        ))}
      </div>
    </div>
  );
}

function Stocks({ p, picked, onPick }: { p: Performance; picked: string | null; onPick: (symbol: string) => void }) {
  const low = Math.min(0, ...p.stocks.map((s) => s.result));
  const span = Math.max(0, ...p.stocks.map((s) => s.result)) - low || 1;
  return (
    <section aria-label="By stock" className="min-w-0 @2xl/perf:@max-4xl/perf:col-span-2">
      <div className="mb-2">
        <Title>By stock</Title>
      </div>
      {/* As tall as the charts beside it; more stocks than that scroll, the cut row says so. */}
      <ScrollArea className="-mx-2" viewportClassName="max-h-52 overscroll-auto pointer-coarse:max-h-62">
        <div className="flex flex-col gap-0.5">
          {p.stocks.map((s) => (
            <button
              key={s.symbol}
              type="button"
              aria-pressed={picked === s.symbol}
              aria-label={`${s.symbol}, ${money(s.result)}, ${count(s.trades)}`}
              onClick={() => onPick(s.symbol)}
              className="grid h-9 w-full shrink-0 cursor-pointer grid-cols-[3.4rem_minmax(0,1fr)_5.2rem] items-center gap-2 rounded-lg px-2 text-left text-[13px] font-medium outline-none transition-colors hover:bg-bg-row focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset aria-pressed:bg-bg-raised pointer-coarse:h-11"
            >
              <span className="truncate font-semibold">{s.symbol}</span>
              <span className="relative h-3">
                <span className={cn("absolute inset-y-0 min-w-0.5 rounded-sm", s.result < 0 ? "bg-critical" : "bg-good")} style={{ left: `${((Math.min(s.result, 0) - low) / span) * 100}%`, width: `${(Math.abs(s.result) / span) * 100}%` }} />
              </span>
              <span className="text-right tabular-nums">{money(s.result)}</span>
            </button>
          ))}
        </div>
      </ScrollArea>
    </section>
  );
}

const OUTCOMES = [
  ["all", "All"],
  ["won", "Won"],
  ["lost", "Lost"],
] as const;

function History({ trades, symbol, onClear }: { trades: readonly PaperTrade[]; symbol: string | null; onClear: () => void }) {
  const [outcome, setOutcome] = useState<Outcome>("all");
  const rows = useMemo(() => ofOutcome(trades, outcome, symbol), [trades, outcome, symbol]);
  const total = totalOf(rows);
  return (
    <section aria-label="History">
      <div className="mb-2 flex flex-wrap items-center gap-x-2.5 gap-y-1">
        <Title>History</Title>
        <span role="status" className="flex min-h-9 min-w-0 flex-1 items-center gap-1 text-[13px] whitespace-nowrap text-muted-foreground tabular-nums pointer-coarse:min-h-11">
          {count(rows.length)} · <span className={cn("font-semibold", tone(total))}>{money(total)}</span>
        </span>
        {symbol && (
          <Button variant="secondary" size="sm" aria-label={`${symbol}: show every stock`} className="h-8 gap-1.5 px-2.5 text-[13px] pointer-coarse:h-11" onClick={onClear}>
            {symbol} <Icon name="clear" />
          </Button>
        )}
        <Choice label="Trades shown" value={outcome} options={OUTCOMES} onPick={setOutcome} className="@max-[34rem]/perf:w-full" />
      </div>
      {/* One height whatever it holds: the owner wants the window no bigger than it is. At its end the
          scroll goes on to the window (overscroll-auto), or a thumb on the list could not leave it. */}
      <ScrollArea key={`${outcome}${symbol}`} className="h-70" viewportClassName="overscroll-auto rounded-lg">
        <ul aria-label="Past trades" className="m-0 flex list-none flex-col gap-1 p-0">
          {rows.map((t) => (
            <Row key={t.id} trade={t} />
          ))}
          {rows.length === 0 && <li className="px-3 py-2 text-[13px] text-text-faint">None</li>}
        </ul>
      </ScrollArea>
    </section>
  );
}

/** Narrow: stock and result over time and prices. Wide: one line, each in its own column. */
function Row({ trade: t }: { trade: PaperTrade }) {
  return (
    <li className="grid min-h-10 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 rounded-lg bg-bg-row px-3 py-1.5 text-[13px] text-muted-foreground tabular-nums [contain-intrinsic-size:auto_3.25rem] [content-visibility:auto] @2xl/perf:grid-cols-[1.2fr_1fr_1.2fr_1.4fr_1fr] @2xl/perf:[contain-intrinsic-size:auto_2.5rem]">
      <span className="truncate text-sm font-semibold text-foreground @2xl/perf:order-2">{t.symbol}</span>
      <span className={cn("text-right text-sm font-semibold @2xl/perf:order-5", tone(t.result))}>{money(t.result)}</span>
      <span className="truncate @2xl/perf:order-1">
        {formatEtDate(t.closedAt)} {formatEtTime(t.closedAt)}
      </span>
      <span className="hidden truncate @2xl/perf:order-3 @2xl/perf:block">
        {t.side === "buy" ? "Long" : "Short"} {formatSize(t.qty)}
      </span>
      <span className="text-right @2xl/perf:order-4">
        {formatPrice(t.entry)} → {formatPrice(t.exit)}
      </span>
    </li>
  );
}
