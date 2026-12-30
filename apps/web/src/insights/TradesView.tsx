import { money } from "@stockwatcher/app-state";
import { formatPrice } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { Button, cn, Dialog, DialogClose, DialogContent, DialogTitle, Input, ScrollArea } from "@stockwatcher/chart-web/ui";
import { alertLine, MAX_REPORT_CHARS, nextToReview, REVIEW_HABITS, REVIEW_SETUPS, reportSummary, reviewDay, reviewHeadline, ruleScore, tradeFacts, tradeLadder, typedPrice, winHeadline, type ReportRead, type ReviewAcct, type ReviewRow, type ReviewRule, type ReviewTrade, type TradeNotes, type TradeReviewView } from "@stockwatcher/shared";
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { showToast } from "../lib/toastStore.ts";
import { useMediaQuery } from "../lib/useMediaQuery.ts";
import { Choice, Curve, Plot, Title } from "../practice/TradePerformance.tsx";
import { review, useTradeReview, useTyped } from "./tradeReview.ts";

// Insights › My trades (owner, 2026-12-30): his real trades from Robinhood's report and his practice
// trades, reviewed one at a time, compared, and turned into the checklist he buys by. Laid out as the
// page he approved (https://claude.ai/artifact/YaPU8VF8kBcbD6QhHzBLb1). The server works out every
// number (crates/server/src/trade_review); this draws them and sends his answers.

const tone = (v: number) => (v > 0.004 ? "text-good" : v < -0.004 ? "text-critical" : "text-muted-foreground");
const fill = (v: number) => (v < 0 ? "bg-critical" : "bg-good");

const ACCTS = [
  ["real", "Real"],
  ["practice", "Practice"],
] as const;
type Page = "trades" | "results" | "checklist";
const PAGES = [
  ["trades", "Trades"],
  ["results", "Results"],
  ["checklist", "Checklist"],
] as const;

export function TradesView() {
  const { acct, view, error, unsaved } = useTradeReview();
  const [page, setPage] = useState<Page>("trades");
  const [adding, setAdding] = useState(false);
  const empty = view !== null && view.trades.length === 0;
  return (
    <div className="@container/perf flex min-h-0 flex-1 flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <Choice label="Account" value={acct} options={ACCTS} onPick={(a: ReviewAcct) => review.setAcct(a)} className="bg-card @max-[34rem]/perf:flex-1" />
        <Choice label="Show" value={page} options={PAGES} onPick={setPage} className="bg-card @max-[34rem]/perf:order-3 @max-[34rem]/perf:w-full" />
        {/* With nothing here yet, bringing trades in is the page's one accent action, further down. */}
        {!(empty && acct === "real" && page !== "checklist") && (
          <Button variant="secondary" className="ml-auto pointer-coarse:h-11" onClick={() => setAdding(true)}>
            <Icon name="plus" /> Add a report
          </Button>
        )}
      </div>
      {(unsaved || (error && view)) && (
        <p role="alert" className="m-0 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-warning/10 px-3 py-2 text-sm">
          <span className="min-w-0 flex-1 basis-48">{unsaved ? `Not saved: ${unsaved}` : error}</span>
          <Button variant="secondary" size="sm" className="pointer-coarse:h-11" onClick={() => (unsaved ? review.retry() : void review.load())}>
            Try again
          </Button>
        </p>
      )}
      {view ? (
        <TradesBody view={view} page={page} onAdd={() => setAdding(true)} />
      ) : error ? (
        <Blank heading="Your trades couldn't be loaded" text={error}>
          <Button className="h-10 px-4 pointer-coarse:h-11" onClick={() => void review.load()}>
            Try again
          </Button>
        </Blank>
      ) : (
        <p className="m-0 text-sm text-text-faint">Loading your trades…</p>
      )}
      <AddReport open={adding} onOpenChange={setAdding} onAdded={() => setPage("trades")} />
    </div>
  );
}

/** Everything under the switches. */
export function TradesBody({ view, page, onAdd }: { view: TradeReviewView; page: Page; onAdd: () => void }) {
  if (page === "checklist") return <Checklist view={view} />;
  if (view.trades.length === 0) {
    return view.acct === "real" ? (
      <Blank heading="See what your own trades teach you" text="Add your Robinhood report. Every finished trade lands here, ready to review.">
        <Button className="h-10 px-4 pointer-coarse:h-11" onClick={onAdd}>
          <Icon name="plus" /> Add a report
        </Button>
      </Blank>
    ) : (
      <Blank heading="No practice trades yet" text="Trades you finish on the practice page land here by themselves." />
    );
  }
  return page === "results" ? <Results view={view} /> : <Trades key={view.acct} view={view} />;
}

const Blank = ({ heading, text, children }: { heading: string; text: string; children?: ReactNode }) => (
  <div className="m-auto flex max-w-sm flex-col items-center gap-3 pb-16 text-center">
    <h2 className="m-0 text-lg font-semibold tracking-tight text-balance">{heading}</h2>
    <p className="m-0 text-sm text-muted-foreground text-pretty">{text}</p>
    {children}
  </div>
);
const Headline = ({ children }: { children: ReactNode }) => <h2 className="m-0 text-xl font-semibold tracking-tight text-balance @3xl/perf:text-2xl">{children}</h2>;

// ---------------------------------------------------------------------------------------- the trades

const FILTERS = [
  ["all", "All"],
  ["todo", "To review"],
  ["won", "Won"],
  ["lost", "Lost"],
] as const;
type Filter = (typeof FILTERS)[number][0];
const passes = (t: ReviewTrade, f: Filter) => f === "all" || (f === "todo" ? !t.review.done : f === "won" ? t.result > 0 : t.result < 0);
/** Rows drawn at once; searching reaches the older ones. */
const SHOWN = 200;

function Trades({ view }: { view: TradeReviewView }) {
  const [filter, setFilter] = useState<Filter>("all");
  const [find, setFind] = useState("");
  const [open, setOpen] = useState<string | null>(null);
  // Beside the list when both fit; over it otherwise. (The 6 px each list keeps at its sides is room for
  // the curve's end point and focus rings, which the scroll area would cut.)
  const beside = useMediaQuery("(min-width: 1024px)");
  const { trades } = view;
  const picked = trades.find((t) => t.id === open) ?? (beside ? (trades.find((t) => !t.review.done) ?? trades[0]) : undefined);
  const list = trades.filter((t) => passes(t, filter) && t.symbol.includes(find.trim().toUpperCase()));
  const most = trades.reduce((m, t) => Math.max(m, Math.abs(t.result)), 0.01);
  const curve = [{ label: "Start", value: 0 }, ...trades.map((t) => ({ label: `${t.symbol}, ${reviewDay(t.endDay)}`, value: t.running })).reverse()];
  const done = (t: ReviewTrade) => {
    const next = nextToReview(trades, t.id);
    review.review(t.id, { done: true });
    setOpen(next);
    if (next === null) showToast("All reviewed");
  };
  const sheet = picked && <Review key={picked.id} trade={picked} rules={view.rules} more={nextToReview(trades, picked.id) !== null} onDone={() => done(picked)} />;
  return (
    <div className="grid min-h-0 flex-1 gap-8 lg:grid-cols-[minmax(0,1fr)_minmax(22rem,26rem)]">
      <ScrollArea className="-mx-1.5 min-h-0" viewportClassName="flex flex-col gap-5 px-1.5 pb-6">
        <Headline>{reviewHeadline(view.stats)}</Headline>
        <Plot name="Running result" bars={curve} read={(b) => `${b.label} · ${money(b.value)}`} on="edges">
          {(at) => <Curve bars={curve} at={at} />}
        </Plot>
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <Choice label="Trades shown" value={filter} options={FILTERS} onPick={setFilter} className="bg-card @max-[34rem]/perf:w-full" />
            <Input aria-label="Find a stock" placeholder="Find a stock" value={find} onChange={(e) => setFind(e.target.value)} autoComplete="off" spellCheck={false} className="h-9 min-w-36 flex-1 basis-36 bg-card @3xl/perf:max-w-56 pointer-coarse:h-11" />
          </div>
          <ul aria-label="Trades" className="m-0 flex list-none flex-col gap-0.5 p-0">
            {list.slice(0, SHOWN).map((t) => (
              <li key={t.id}>
                <TradeRow trade={t} most={most} on={beside && t.id === picked?.id} onOpen={() => setOpen(t.id)} />
              </li>
            ))}
          </ul>
          {list.length === 0 && <p className="m-0 text-sm text-text-faint">{filter === "todo" && find === "" ? "Everything is reviewed" : "Nothing matches"}</p>}
          {list.length > SHOWN && <p className="m-0 text-[13px] text-text-faint">Showing the latest {SHOWN}. Search to find older ones.</p>}
        </div>
        {view.open.length > 0 && (
          <section className="flex flex-col gap-1.5">
            <Title>Still open</Title>
            <ul className="m-0 flex list-none flex-wrap gap-x-5 gap-y-1 p-0 text-sm text-muted-foreground tabular-nums">
              {view.open.map((o) => (
                <li key={`${o.symbol}${o.day}`}>
                  <span className="font-semibold text-foreground">{o.symbol}</span> {+o.qty.toFixed(4)} at {formatPrice(o.entry)}
                </li>
              ))}
            </ul>
          </section>
        )}
        {view.orphans > 0 && (
          <p className="m-0 text-[13px] text-muted-foreground text-pretty">
            {view.orphans} {view.orphans === 1 ? "sell is" : "sells are"} left out because the buy isn't in your reports. Adding a longer report usually fixes it.
          </p>
        )}
      </ScrollArea>
      {beside ? (
        // A new trade starts at its top.
        <ScrollArea key={picked?.id} className="-mx-1.5 min-h-0" viewportClassName="px-1.5 pb-6">
          {sheet}
        </ScrollArea>
      ) : (
        <Dialog open={open !== null && picked !== undefined} onOpenChange={(o) => !o && setOpen(null)}>
          <DialogContent className="@container/perf max-w-lg overflow-hidden">
            <DialogTitle>Review {picked?.symbol}</DialogTitle>
            <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="absolute top-3 right-3 z-10 text-muted-foreground" />}>
              <Icon name="clear" />
            </DialogClose>
            <ScrollArea key={picked?.id} className="min-h-0 flex-1" viewportClassName="p-4 @md/perf:p-5">
              {sheet}
            </ScrollArea>
          </DialogContent>
        </Dialog>
      )}
    </div>
  );
}

function TradeRow({ trade: t, most, on, onOpen }: { trade: ReviewTrade; most: number; on: boolean; onOpen: () => void }) {
  return (
    <button
      type="button"
      aria-current={on || undefined}
      onClick={onOpen}
      className="grid min-h-12 w-full cursor-pointer grid-cols-[minmax(0,2fr)_minmax(0,1fr)_auto] items-center gap-3 rounded-lg px-3 @max-[24rem]/perf:px-2 py-1.5 text-left outline-none transition-colors [contain-intrinsic-size:auto_3rem] [content-visibility:auto] hover:bg-bg-row focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset aria-current:bg-bg-row"
    >
      <span className="flex min-w-0 flex-col">
        <span className="truncate text-sm font-semibold">{t.symbol}</span>
        <span className="truncate text-[13px] text-muted-foreground">
          {reviewDay(t.endDay)}
          {t.review.setup && ` · ${t.review.setup}`}
          {!t.review.done && " · to review"}
        </span>
      </span>
      <span aria-hidden className="h-2">
        <span className={cn("block h-full rounded-sm", fill(t.result))} style={{ width: `${Math.max(3, (Math.abs(t.result) / most) * 100)}%` }} />
      </span>
      <span className={cn("min-w-18 text-right text-sm font-semibold tabular-nums", tone(t.result))}>{money(t.result)}</span>
    </button>
  );
}

// ------------------------------------------------------------------------------------- one trade's review

function Review({ trade: t, rules, more, onDone }: { trade: ReviewTrade; rules: readonly ReviewRule[]; more: boolean; onDone: () => void }) {
  const r = t.review;
  const save = (change: Partial<TradeNotes>) => review.review(t.id, change);
  const lesson = useTyped(r.lesson ?? "", (text) => save({ lesson: text.trim() || undefined }));
  const alert = alertLine(t);
  const asked = rules.filter((x) => x.on);
  // A setup he no longer picks from still shows on the trades that have it.
  const setups = r.setup && !(REVIEW_SETUPS as readonly string[]).includes(r.setup) ? [...REVIEW_SETUPS, r.setup] : REVIEW_SETUPS;
  return (
    <section aria-label={`Review ${t.symbol}`} className="flex flex-col gap-6">
      <div className="flex flex-col gap-1">
        <div className="flex items-baseline gap-3 pr-10 lg:pr-0">
          <h2 className="m-0 min-w-0 truncate text-xl font-semibold tracking-tight">{t.symbol}</h2>
          <span className={cn("text-xl font-semibold tabular-nums", tone(t.result))}>{money(t.result)}</span>
        </div>
        <p className="m-0 text-[13px] text-muted-foreground">{tradeFacts(t)}</p>
      </div>
      <Ladder trade={t} />
      {alert && <p className="m-0 -mt-2 text-[13px] text-muted-foreground">{alert}</p>}
      <Ask heading="What was the setup?">
        <div className="flex flex-wrap gap-1.5">
          {setups.map((s) => (
            <Chip key={s} on={r.setup === s} onPick={() => save({ setup: r.setup === s ? undefined : s })}>
              {s}
            </Chip>
          ))}
        </div>
      </Ask>
      <Ask heading="What did you plan?">
        <div className="grid grid-cols-2 gap-3">
          <Price label="Stop" value={r.stop} onSave={(stop) => save({ stop })} />
          <Price label="Target" value={r.target} onSave={(target) => save({ target })} />
        </div>
      </Ask>
      {asked.length > 0 && (
        <Ask heading="Before you bought, was this true?">
          <ul className="m-0 flex list-none flex-col gap-3 p-0">
            {asked.map((rule) => (
              <Check key={rule.id} text={rule.text} value={r.checks[rule.id]} onPick={(v) => save({ checks: without(r.checks, rule.id, v) })} />
            ))}
          </ul>
        </Ask>
      )}
      <Ask heading="How did you handle it?">
        <div className="flex flex-wrap gap-1.5">
          {REVIEW_HABITS.map((h) => {
            const on = r.habits.includes(h);
            return (
              <Chip key={h} on={on} onPick={() => save({ habits: on ? r.habits.filter((x) => x !== h) : [...r.habits, h] })}>
                {h}
              </Chip>
            );
          })}
        </div>
      </Ask>
      <Ask heading="What did it teach you?">
        <Input
          render={<textarea rows={3} />} // native-ok: Base UI's own field, as several lines; it keeps the app's look
          aria-label="What it taught you"
          placeholder="One sentence is enough"
          maxLength={500}
          value={lesson.value}
          onChange={(e) => lesson.onChange(e.target.value)}
          onBlur={() => lesson.onBlur()}
          className="h-auto min-h-20 resize-none py-2 leading-snug [field-sizing:content] [scrollbar-width:none]"
        />
      </Ask>
      {r.done ? (
        <Button variant="secondary" className="h-10 self-start px-4 pointer-coarse:h-11" onClick={() => save({ done: false })}>
          Mark as not reviewed
        </Button>
      ) : (
        <Button className="h-10 self-start px-4 pointer-coarse:h-11" onClick={onDone}>
          {more ? "Done, next trade" : "Done"}
        </Button>
      )}
    </section>
  );
}

/** Answering a rule the same way twice takes the answer back. */
function without(checks: Readonly<Record<string, boolean>>, id: string, v: boolean): Record<string, boolean> {
  const { [id]: was, ...rest } = checks;
  return was === v ? rest : { ...rest, [id]: v };
}

const Ask = ({ heading, children }: { heading: string; children: ReactNode }) => (
  <div className="flex flex-col gap-2.5">
    <Title>{heading}</Title>
    {children}
  </div>
);

function Chip({ on, onPick, children }: { on: boolean; onPick: () => void; children: ReactNode }) {
  return (
    <Button variant="secondary" size="sm" aria-pressed={on} onClick={onPick} className={cn("h-8 px-3 text-[13px] pointer-coarse:h-11", on ? "bg-foreground text-background hover:bg-foreground/85" : "text-muted-foreground hover:text-foreground")}>
      {children}
    </Button>
  );
}

function Price({ label, value, onSave }: { label: string; value: number | undefined; onSave: (v: number | undefined) => void }) {
  const id = useId();
  const typed = useTyped(value === undefined ? "" : String(value), (text) => {
    const p = typedPrice(text);
    if (p !== null) onSave(p);
  });
  const bad = typedPrice(typed.value) === null;
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <label htmlFor={id} className="text-[13px] text-muted-foreground">
        {label}
      </label>
      <Input id={id} inputMode="decimal" autoComplete="off" value={typed.value} onChange={(e) => typed.onChange(e.target.value)} onBlur={() => typed.onBlur(bad)} aria-invalid={bad} aria-describedby={bad ? `${id}-bad` : undefined} className="h-10 tabular-nums pointer-coarse:h-11" />
      {bad && (
        <span id={`${id}-bad`} className="text-[13px] text-warning">
          Enter a price, like 2.15
        </span>
      )}
    </div>
  );
}

function Check({ text, value, onPick }: { text: string; value: boolean | undefined; onPick: (v: boolean) => void }) {
  return (
    <li className="flex items-center justify-between gap-4">
      <span className="min-w-0 text-sm text-pretty">{text}</span>
      <span role="group" aria-label={text} className="flex shrink-0 gap-1">
        {([true, false] as const).map((v) => (
          <Chip key={String(v)} on={value === v} onPick={() => onPick(v)}>
            {v ? "Yes" : "No"}
          </Chip>
        ))}
      </span>
    </li>
  );
}

/** Entry, exit, stop and target on one rail: how far it went, against the plan. */
function Ladder({ trade: t }: { trade: ReviewTrade }) {
  const marks = tradeLadder(t);
  const [a, b] = [marks[0]!.at, marks[1]!.at];
  return (
    <div role="img" aria-label={marks.map((m) => `${m.label} ${formatPrice(m.price)}`).join(", ")} className="relative h-25 text-[13px] leading-tight">
      <span className="absolute inset-x-0 top-1/2 h-1.5 -translate-y-1/2 rounded-full bg-bg-raised" />
      <span className={cn("absolute top-1/2 h-1.5 -translate-y-1/2", fill(t.result))} style={{ left: `${Math.min(a, b) * 100}%`, width: `${Math.abs(a - b) * 100}%` }} />
      {marks.map((m) => {
        const plan = m.label === "Stop" || m.label === "Target";
        return (
          <span key={m.label} className="absolute inset-y-0" style={{ left: `${m.at * 100}%` }}>
            <span className={cn("absolute top-1/2 w-1 -translate-1/2 rounded-full", plan ? "h-4 bg-muted-foreground" : "h-6 bg-foreground")} />
            {m.row && (
              <span className={cn("absolute flex -translate-x-1/2 flex-col items-center whitespace-nowrap", m.row === "above" ? "bottom-[calc(50%+1rem)]" : "top-[calc(50%+1rem)]")}>
                <span className={cn("font-semibold tabular-nums", plan && "text-muted-foreground")}>{formatPrice(m.price)}</span>
                <span className="text-muted-foreground">{m.label}</span>
              </span>
            )}
          </span>
        );
      })}
    </div>
  );
}

// --------------------------------------------------------------------------------------- the results

function Results({ view }: { view: TradeReviewView }) {
  const s = view.stats;
  const most = Math.max(s.averageWin, s.averageLoss, 0.01);
  const ahead = s.need === undefined || s.rate >= s.need;
  const noted = view.trades.some((t) => t.review.setup || t.review.habits.length > 0);
  return (
    <ScrollArea className="-mx-1.5 min-h-0 flex-1" viewportClassName="flex flex-col gap-8 px-1.5 pb-6">
      <div className="flex flex-col gap-1.5">
        <Headline>{winHeadline(s)}</Headline>
        {s.trades < view.enough && (
          <p className="m-0 text-sm text-muted-foreground text-pretty">
            Only {s.trades} {s.trades === 1 ? "trade" : "trades"} so far. Treat all of this as a hint until you have about {view.enough}.
          </p>
        )}
      </div>
      <div className="grid gap-x-10 gap-y-7 @2xl/perf:grid-cols-3">
        <section className="flex min-w-0 flex-col gap-3">
          <Title>How often you win</Title>
          <div role="img" aria-label={`You win ${Math.round(s.rate * 100)}%${s.need === undefined ? "" : `, and break even at ${Math.round(s.need * 100)}%`}`} className="relative h-3 rounded-full bg-bg-raised">
            <span className={cn("absolute inset-y-0 left-0 rounded-full", ahead ? "bg-good" : "bg-critical")} style={{ width: `${s.rate * 100}%` }} />
            {s.need !== undefined && <span className="absolute -inset-y-1 w-0.5 -translate-x-1/2 rounded-full bg-foreground" style={{ left: `${s.need * 100}%` }} />}
          </div>
          <p className="m-0 flex flex-wrap justify-between gap-x-3 text-[13px] text-muted-foreground tabular-nums">
            <span>
              {s.wins} of {s.trades} won
            </span>
            {s.need !== undefined && <span>Break even at {Math.round(s.need * 100)}%</span>}
          </p>
        </section>
        <section className="flex min-w-0 flex-col gap-3">
          <Title>Average win and loss</Title>
          <div className="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2 text-[13px]">
            {(
              [
                ["Win", s.averageWin, "bg-good"],
                ["Loss", s.averageLoss, "bg-critical"],
              ] as const
            ).map(([name, v, color]) => (
              <div key={name} className="contents">
                <span className="text-muted-foreground">{name}</span>
                <span className="h-3">
                  <span className={cn("block h-full rounded-sm", color)} style={{ width: `${(v / most) * 100}%` }} />
                </span>
                <span className="text-right font-semibold tabular-nums">${v.toFixed(2)}</span>
              </div>
            ))}
          </div>
        </section>
        <section className="flex min-w-0 flex-col gap-1">
          <Title>Average trade</Title>
          <p className={cn("m-0 text-3xl font-semibold tracking-tight tabular-nums", tone(s.average))}>{money(s.average)}</p>
        </section>
      </div>
      {!noted && <p className="m-0 text-sm text-muted-foreground text-pretty">Review a few trades and this page also compares your setups and habits.</p>}
      {/* Columns, not a grid: the comparisons differ in length, and columns fill evenly with any number of them. */}
      <div className="gap-x-10 @2xl/perf:columns-2 @5xl/perf:columns-3">
        {view.groups.map((g) => (
          <Group key={g.name} name={g.name} rows={g.rows} />
        ))}
      </div>
      {view.groups.some((g) => g.rows.some((r) => r.few)) && <p className="m-0 text-[13px] text-text-faint">Faded rows have too few trades to judge.</p>}
    </ScrollArea>
  );
}

function Group({ name, rows }: { name: string; rows: readonly ReviewRow[] }) {
  const most = rows.reduce((m, r) => Math.max(m, Math.abs(r.total)), 0.01);
  return (
    <section className="mb-7 flex min-w-0 break-inside-avoid flex-col gap-3">
      <Title>{name}</Title>
      <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
        {rows.map((r) => (
          <li key={r.name} className={cn("grid grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)_5rem] items-center gap-3 text-sm", r.few && "opacity-60")}>
            <span className="flex min-w-0 flex-col leading-snug">
              <span className="truncate">{r.name}</span>
              <span className="text-[13px] text-muted-foreground tabular-nums">
                {r.wins} of {r.trades} won
              </span>
            </span>
            <span aria-hidden className="h-2.5">
              <span className={cn("block h-full rounded-sm", fill(r.total))} style={{ width: `${Math.max(3, (Math.abs(r.total) / most) * 100)}%` }} />
            </span>
            <span className={cn("text-right font-semibold tabular-nums", tone(r.total))}>{money(r.total)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

// ------------------------------------------------------------------------------------- the checklist

function Checklist({ view }: { view: TradeReviewView }) {
  const [text, setText] = useState("");
  const [on, off] = [view.rules.filter((r) => r.on), view.rules.filter((r) => !r.on)];
  const lessons = view.trades.filter((t) => t.review.lesson).slice(0, 40);
  const add = async (rule: string) => {
    if (!rule.trim() || !(await review.addRule(rule.trim()))) return false;
    showToast("Added to your checklist");
    return true;
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    // Kept when it could not be saved.
    if (await add(text)) setText("");
  };
  const put = async (r: ReviewRule, to: boolean) => {
    if (await review.setRule(r.id, to)) showToast(to ? "Back on your checklist" : "Removed from your checklist", { action: { label: "Undo", run: () => void review.setRule(r.id, !to) } });
  };
  return (
    <ScrollArea className="-mx-1.5 min-h-0 flex-1" viewportClassName="flex flex-col gap-6 px-1.5 pb-6">
      <div className="flex flex-col gap-1.5">
        <Headline>Your checklist for the next trade</Headline>
        <p className="m-0 text-sm text-muted-foreground text-pretty">Each rule is asked when you review a trade, so you see whether it earns its place.</p>
      </div>
      <div className="grid gap-x-12 gap-y-8 @3xl/perf:grid-cols-2">
        <section aria-label="Rules" className="flex min-w-0 flex-col gap-4">
          <List>
            {on.map((r) => (
              <Line key={r.id} text={r.text} sub={ruleScore(r)} action="Remove" onAction={() => void put(r, false)} />
            ))}
          </List>
          <form onSubmit={(e) => void submit(e)} className="flex gap-2">
            <Input aria-label="A new rule" placeholder="Add a rule" maxLength={140} autoComplete="off" value={text} onChange={(e) => setText(e.target.value)} className="h-10 flex-1 bg-card pointer-coarse:h-11" />
            <Button type="submit" className="h-10 px-4 pointer-coarse:h-11" disabled={!text.trim()}>
              Add
            </Button>
          </form>
          {off.length > 0 && (
            <>
              <Title>Set aside</Title>
              <List>
                {off.map((r) => (
                  <Line key={r.id} text={r.text} sub={ruleScore(r)} action="Put back" onAction={() => void put(r, true)} />
                ))}
              </List>
            </>
          )}
        </section>
        <section className="flex min-w-0 flex-col gap-4">
          <Title>What your trades taught you</Title>
          {lessons.length === 0 && <p className="m-0 text-sm text-muted-foreground text-pretty">The lessons you write in your reviews collect here.</p>}
          <List>
            {lessons.map((t) => {
              const known = view.rules.some((r) => r.on && r.text === t.review.lesson);
              return <Line key={t.id} text={t.review.lesson!} sub={`${t.symbol}, ${reviewDay(t.endDay)}, ${money(t.result)}`} action={known ? "On your checklist" : "Make it a rule"} disabled={known} onAction={() => void add(t.review.lesson!)} />;
            })}
          </List>
        </section>
      </div>
    </ScrollArea>
  );
}

const List = ({ children }: { children: ReactNode }) => <ul className="m-0 flex list-none flex-col gap-4 p-0">{children}</ul>;
function Line({ text, sub, action, disabled, onAction }: { text: string; sub: string; action: string; disabled?: boolean; onAction: () => void }) {
  return (
    <li className="flex items-start justify-between gap-4">
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="text-sm text-pretty [overflow-wrap:anywhere]">{text}</span>
        <span className="flex flex-wrap gap-x-3 text-[13px] text-muted-foreground tabular-nums">
          {sub.split(" · ").map((part) => (
            <span key={part}>{part}</span>
          ))}
        </span>
      </span>
      <Button variant="ghost" size="sm" disabled={disabled} aria-label={`${action}: ${text}`} onClick={onAction} className="text-muted-foreground pointer-coarse:h-11">
        {action}
      </Button>
    </li>
  );
}

// ------------------------------------------------------------------------------------ adding a report

function AddReport({ open, onOpenChange, onAdded }: { open: boolean; onOpenChange: (open: boolean) => void; onAdded: () => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-lg overflow-hidden">
        <AddReportBody
          onAdded={() => {
            onOpenChange(false);
            onAdded();
          }}
        />
      </DialogContent>
    </Dialog>
  );
}

function AddReportBody({ onAdded }: { onAdded: () => void }) {
  const file = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [name, setName] = useState<string | null>(null);
  const [got, setGot] = useState<{ text: string; read: ReportRead | null; why: string | null } | null>(null);
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState(false);

  // The server says what is in it before anything is added.
  useEffect(() => {
    if (!text.trim()) return;
    let live = true;
    const say = (read: ReportRead | null, why: string | null) => live && setGot({ text, read, why });
    const id = setTimeout(() => {
      if (text.length > MAX_REPORT_CHARS) return void say(null, "That file is too big. Make a report for a shorter period.");
      review.read(text).then(
        (r) => say(r, null),
        (e: unknown) => say(null, e instanceof Error ? e.message : String(e)),
      );
    }, 250);
    return () => {
      live = false;
      clearTimeout(id);
    };
  }, [text]);
  const now = got?.text === text && text.trim() ? got : null;
  const ready = now?.read?.kind != null && now.read.buys + now.read.sells > 0;

  const take = async (f: File | undefined) => {
    if (!f) return;
    try {
      setText(await f.text());
      setName(f.name);
    } catch {
      setGot({ text, read: null, why: "That file couldn't be opened." });
    }
  };
  const add = async () => {
    setBusy(true);
    try {
      const { added = 0, undo } = await review.add(text);
      onAdded();
      showToast(added === 0 ? "You already had all of these" : `Added ${added} ${added === 1 ? "buy or sell" : "buys and sells"}`, undo === undefined ? {} : { ms: 8000, action: { label: "Undo", run: () => void review.undo(undo) } });
    } catch (e) {
      setGot({ text, read: now?.read ?? null, why: e instanceof Error ? e.message : String(e) });
      setBusy(false);
    }
  };
  return (
    <>
      <div className="flex items-center gap-3 px-5 pt-4 pb-3">
        <DialogTitle className="not-sr-only m-0 flex-1 text-base font-semibold">Add your trades</DialogTitle>
        <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="text-muted-foreground" />}>
          <Icon name="clear" />
        </DialogClose>
      </div>
      <ScrollArea className="min-h-0 flex-1" viewportClassName="flex flex-col gap-5 px-5 pb-5">
        <ol className="m-0 flex list-decimal flex-col gap-1 pl-5 text-sm text-muted-foreground marker:text-text-faint">
          <li>In Robinhood, open Account, then Reports and statements.</li>
          <li>Under Reports, make an Account activity report.</li>
          <li>Download the CSV file and choose it here.</li>
        </ol>
        <div
          onDragOver={(e) => {
            e.preventDefault();
            setOver(true);
          }}
          onDragLeave={() => setOver(false)}
          onDrop={(e) => {
            e.preventDefault();
            setOver(false);
            void take(e.dataTransfer.files[0]);
          }}
          className={cn("flex flex-col items-center gap-2 rounded-xl bg-bg-row px-4 py-6 text-center transition-colors", over && "bg-bg-raised")}
        >
          {/* Only a hidden file input can open the system's file window; the button is ours. */}
          <input ref={file} type="file" accept=".csv,text/csv,text/plain" hidden onChange={(e) => (void take(e.target.files?.[0]), (e.target.value = ""))} /> {/* native-ok: hidden, see above */}
          <Button variant={ready ? "secondary" : "default"} className={cn("h-10 px-4 pointer-coarse:h-11", ready && "bg-bg-raised")} onClick={() => file.current?.click()}>
            {name ? "Choose another file" : "Choose the file"}
          </Button>
          <span className="max-w-full truncate text-[13px] text-muted-foreground">{name ?? "or drop it here"}</span>
        </div>
        {!name && (
          <Input
            render={<textarea rows={2} />} // native-ok: Base UI's own field, as in the review
            aria-label="Or paste the rows"
            placeholder="Or paste the rows, with their heading"
            spellCheck={false}
            value={text}
            onChange={(e) => setText(e.target.value)}
            className="h-auto resize-none py-2 font-mono text-xs [scrollbar-width:none]"
          />
        )}
        {now && (
          <p role="status" className={cn("m-0 text-sm text-pretty", (now.why || !ready) && "text-warning")}>
            {now.why ?? reportSummary(now.read!)}
          </p>
        )}
        {ready && (
          <Button className="h-10 self-start px-4 pointer-coarse:h-11" disabled={busy} onClick={() => void add()}>
            {busy ? "Adding…" : "Add these trades"}
          </Button>
        )}
        <p className="m-0 text-[13px] text-text-faint text-pretty">Adding the same report again never counts a trade twice. Your trades stay on your own server.</p>
      </ScrollArea>
    </>
  );
}
