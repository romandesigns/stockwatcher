import { Icon } from "@stockwatcher/chart-web";
import { cn, ScrollArea, Tip } from "@stockwatcher/chart-web/ui";
import { formatEtTime } from "@stockwatcher/chart-core";
import { burstsInfoGlyph, rocketRecordGlyph, rocketRowGlyphs, type RocketRowWire, rocketHeaderView, rocketAlert, rocketServerNow, rocketRowMarks, rocketSectionsView, rocketShadowView, type RocketRowView, type RocketSectionsView, type RocketShadowRowView, type RocketShadowView, type RocketState, type RocketTone, type RowMarks, withZoneSections } from "@stockwatcher/shared";
import { memo, useMemo } from "react";
import { useTickerPress } from "../lib/useTickerPress.ts";
import { Glyph } from "../glyphs/Glyph.tsx";
import { useRowValues } from "../glyphs/ValuesCard.tsx";
import { StarButton } from "../favorites/StarButton.tsx";
import { Reveal } from "./Reveal.tsx";
import { Flame, MarksLine, RowLine } from "./RowMarks.tsx";
import { SpreadChip } from "./SpreadChip.tsx";
import { ConfidenceChip } from "./ConfidenceChip.tsx";
import { NoQuoteChip } from "./NoQuoteChip.tsx";
import { SpikeChip } from "./SpikeChip.tsx";
import { AlertCountChip } from "./AlertCountChip.tsx";
import { PlanButton } from "../opportunity/PlanButton.tsx";
import { PanelGrip } from "./PanelGrip.tsx";


/**
 * The inset edge a momentum state earns (the Ross cue edge: a filled shadow, never a border):
 * amber while building, accent while breaking out (with a faint wash) or running. Quiet states
 * get none.
 */
const EDGE: Partial<Record<RocketTone, string>> = {
  warning: "shadow-[inset_3px_0_0_var(--warning)]",
  accent: "shadow-[inset_3px_0_0_var(--accent)]",
};

/**
 * Runners (owner, 2026-10-21/22; EXPERIMENTAL): symbols the server's strategy flags as likely to
 * start a +30 % leg soon, each then watched for bullish momentum until 20:00 ET. Rows are ordered
 * by their momentum state (breaking out first; fading rows are left out) and colour-coded in the Ross row
 * language: accent for a breakout (pulsing) or a run, amber while building and on a halt, a
 * pullback muted with its depth and the micro-pullback trigger meter. Green only
 * for the strict outcome tag. The header counts what is building or breaking out. Pressing a row
 * loads it into the selected chart; tap, then hold copies the ticker. Server feed only.
 *
 * Buying bursts (2026-10-22) sit in their own section at the top, newest first: heavy buying
 * confirmed on the tape, typically about halfway into a move, so each row says how far the burst
 * already went and what typically remains, never "buy". The accent marks only a live burst (its
 * pulsing dot and edge while fresh and pending); green and red only its strict outcome tag.
 *
 * Running entries (2026-10-22, `kind: "running"`) sit with the flags in the same strongest-first
 * order: a stock that IS running by a price-relative rule on the tape, not a forecast. Every row
 * carries a quiet source chip ("R2 flag", "Burst", "Running") so an early pick stays
 * distinguishable from a move already under way; the chip never spends accent. "Run +20%" rows
 * (`kind: "run"`, the research labeller's +20 % leg) are the fourth source and sit there too,
 * measured from their entry like a running row; "Fast move" rows (`kind: "fast"`, +8 % in 60 s
 * or +12 % in 15 s, held, with real trading) the fifth.
 *
 * Nothing empty is drawn (owner, 2026-10-22): no Bursts section without bursts, no Flags without
 * flags, and no panel at all (DashboardPanels hides it) while off, not yet known or empty. While a socket
 * reconnects the last rows stay, dimmed and labelled.
 *
 * It takes its state, not the channel: the dashboard layout subscribes (useRocket) to decide whether
 * the panel shows and passes the same state down, and tests render it without a socket.
 *
 * A row whose symbol came down into a volume shelf (the frame's `zones`, shared zones.ts) shows the
 * shelf glyph (2026-12-06; it was a full-width sentence line): in it, held ✓ or lost ✗, with the
 * range and the research base rate in its tooltip.
 *
 * The Shadow section (2026-11-17) sits last: research detectors measured BESIDE production, never
 * part of it (crates/server/src/n1_live, the N1 "early leg"). Each row is labelled by its section
 * and chip, quiet throughout (no accent, no edge, no outcome colour): a shadow fire is something
 * to measure, not a call. Present only on a day it fired.
 *
 * Each row ends its second line with the alert's fire-time spread (owner, 2026-11-19; SpreadChip,
 * packages/shared spread.ts): "Spread 0.42%" quiet up to 100 bp, amber to 300 bp, red past it. It
 * is the cost of trading the alert, which the 2026-11-19 diagnostics found decides whether one is
 * worth taking. No chip when the server had no market quote.
 */
export function RocketPanelView({ state, onPick }: { state: RocketState; onPick: (symbol: string) => void }) {
  const { enabled, panel } = state;
  // The server's market clock: the channel re-renders on its clock frames, so ages move with it.
  const now = rocketServerNow(state) ?? 0;
  const { bursts, runners: rows }: RocketSectionsView = panel ? withZoneSections(rocketSectionsView(panel, now), panel.zones) : { bursts: null, runners: [] };
  // The lighter rows' marks (rowMarks.ts), by row key (the wire id).
  const marks: MarksById = new Map((panel?.rows ?? []).map((w) => [w.id, { marks: rocketRowMarks(w, now, formatEtTime), trigger: w.levels?.trigger ?? null, wire: w }]));
  const head = panel ? rocketHeaderView(panel, state.connected) : null;
  const shadow = panel ? rocketShadowView(panel) : null;
  const record = panel && head ? rocketRecordGlyph(panel, [head.ranLater, head.placeholder ? `${head.strategy} (placeholder)` : head.strategy, head.history].filter(Boolean).join(" · ")) : null;
  return (
    <aside aria-labelledby="rocket-title" className="flex min-h-0 min-w-0 flex-col gap-2 rounded-xl bg-card p-2.5">
      <div data-panel-header className="relative flex items-center gap-2 px-1">
        <PanelGrip />
        <h2 id="rocket-title" className="panel-title">
          Runners
        </h2>
        <span className="rounded bg-bg-raised px-1.5 py-px text-[10px] font-medium text-muted-foreground">Experimental</span>
        {head && head.attention > 0 && (
          <span className="inline-flex h-[22px] items-center gap-1.5 rounded-full bg-primary/15 px-2 text-[11px] text-primary" aria-label={`${head.attention} building or breaking out`}>
            <span className="size-1.5 animate-pulse rounded-full bg-primary motion-reduce:animate-none" aria-hidden />
            {head.attention}
          </span>
        )}
        {/* "3 of 11 rocketed today" and the strategy line are one dot strip (2026-12-06): filled =
            rocketed by the strict outcome; the words are its tooltip and accessible name. */}
        {head && panel && (record ? <Glyph g={record} className="ml-auto" testId="rocket-record" /> : <span className="ml-auto truncate font-mono text-[11px] text-muted-foreground">{head.record}</span>)}
      </div>
      {panel && !state.connected && <p role="status" className="m-0 px-1 text-[11px] text-warning">Reconnecting · last known flags</p>}
      {/* Each section only while it has rows (owner, 2026-10-22), its heading included; the whole
          panel is hidden at 0 (DashboardPanels). Sections open and close by their real height. */}
      {enabled === true && (
        <ScrollArea className={cn("transition-opacity duration-200 motion-reduce:transition-none", panel && !state.connected && "opacity-60")} viewportClassName="flex flex-col">
          <Reveal show={(bursts?.rows.length ?? 0) > 0}>
            {bursts && (
              <section aria-labelledby="burst-title" className="flex flex-col gap-1 pb-3">
                <div className="flex items-center gap-1.5 px-1">
                  <Icon name="trend" className="size-3.5 text-muted-foreground" />
                  <h3 id="burst-title" className="m-0 text-xs font-semibold">
                    Bursts
                  </h3>
                  {/* What a burst is and what the research measured, behind ⓘ (was a paragraph). */}
                  <Glyph g={burstsInfoGlyph()} />
                  <span className="ml-auto font-mono text-[11px] text-muted-foreground tabular-nums">{bursts.head.count}</span>
                </div>
                <RowList rows={bursts.rows} marks={marks} onPick={onPick} />
              </section>
            )}
          </Reveal>
          <Reveal show={rows.length > 0}>
            <section aria-label="Flags" className="flex flex-col">
              {/* The heading only beside a Bursts section: alone, the panel's title says it. */}
              <Reveal show={(bursts?.rows.length ?? 0) > 0}>
                <h3 className="m-0 px-1 pb-1 text-xs font-semibold">Flags &amp; running</h3>
              </Reveal>
              <RowList rows={rows} marks={marks} onPick={onPick} />
            </section>
          </Reveal>
          <Reveal show={(shadow?.rows.length ?? 0) > 0}>{shadow && <ShadowSection shadow={shadow} onPick={onPick} />}</Reveal>
        </ScrollArea>
      )}
    </aside>
  );
}

/** The Shadow section: today's shadow fires, newest first (module docs). */
function ShadowSection({ shadow, onPick }: { shadow: RocketShadowView; onPick: (symbol: string) => void }) {
  return (
    <section aria-labelledby="rocket-shadow-title" className="flex flex-col gap-1 pt-3" data-testid="rocket-shadow">
      <div className="flex items-center gap-1.5 px-1">
        <Icon name="insights" className="size-3.5 text-muted-foreground" />
        <h3 id="rocket-shadow-title" className="m-0 text-xs font-semibold">
          Shadow
        </h3>
        <Tip label="Research detector measured beside production. It does not change any Runners alert.">
          <span className="rounded bg-bg-raised px-1.5 py-px text-[10px] font-medium text-muted-foreground">{shadow.label}</span>
        </Tip>
        <span className="ml-auto font-mono text-[11px] text-muted-foreground tabular-nums">{shadow.rows.length} today</span>
      </div>
      <ul className="m-0 flex list-none flex-col gap-1 p-0">
        {shadow.rows.map((r) => (
          <li key={`${r.symbol}-${r.at}`} className="@container/row relative">
            <ShadowRow row={r} onPick={onPick} />
            <StarButton symbol={r.symbol} className="absolute top-1 right-1" />
          </li>
        ))}
      </ul>
    </section>
  );
}

const ShadowRow = memo(function ShadowRow({ row: r, onPick }: { row: RocketShadowRowView; onPick: (symbol: string) => void }) {
  const press = useTickerPress(r.symbol, () => onPick(r.symbol));
  return (
    <button
      type="button"
      {...press}
      aria-label={`${r.aria}. Load into the selected chart`}
      data-kind="shadow"
      className="flex w-full cursor-pointer touch-manipulation flex-col gap-1 bg-bg-row px-2.5 py-2 text-left font-mono outline-none select-none transition-colors duration-300 hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none pointer-coarse:min-h-11"
    >
      <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 pr-7">
        <span className="text-sm font-semibold">{r.symbol}</span>
        <span className="text-sm tabular-nums">{r.price}</span>
        <span className="text-xs text-muted-foreground tabular-nums">{r.gain}</span>
        <span className="ml-auto text-[11px] text-muted-foreground tabular-nums">{formatEtTime(r.at, true)}</span>
      </span>
      <span className="flex min-w-0 items-center gap-1.5 font-sans text-xs text-muted-foreground">
        <span className="truncate">{r.evidence}</span>
        {!r.notified && <span className="shrink-0 text-text-faint">· not sent</span>}
      </span>
    </button>
  );
});

/** A row's marks and its setup's trigger (micros), by the row's key (its wire id). */
type MarksById = ReadonlyMap<string, { marks: RowMarks; trigger: number | null; wire: RocketRowWire }>;

const NO_MARKS: RowMarks = { flame: null, pillars: null, rvol: null, news: null, path: null, zone: null, stage: null, tail: null };

function RowList({ rows, marks, onPick }: { rows: RocketRowView[]; marks: MarksById; onPick: (symbol: string) => void }) {
  return (
    <ul className="m-0 flex list-none flex-col gap-1 p-0">
      {rows.map((r) => {
        const wire = marks.get(r.key)?.wire;
        return (
        <li key={r.key} className="@container/row relative">
          <RocketRow row={r} marks={marks.get(r.key)?.marks ?? NO_MARKS} trigger={marks.get(r.key)?.trigger ?? null} wire={marks.get(r.key)?.wire ?? null} onPick={onPick} />
          {/* Beside the row, not in it (a button cannot hold a button). */}
          <StarButton symbol={r.symbol} className="absolute top-1 right-1" />
          {wire && <PlanButton from={() => rocketAlert(wire)} className="absolute right-1 bottom-1" />}
        </li>
        );
      })}
    </ul>
  );
}

/**
 * One Runners row (owner, 2026-12-06, "visual, not numeric"): the ticker, the price dimmed (the one
 * number a row keeps) and the Δ bar with the day line; the second line is glyphs: the Runners path
 * with its time ring, a burst's move against the typical, the volume shelf, the momentum state as
 * its shape, the outcome race once resolved and the setup's stage and meter. Every exact value is
 * on hover, in the values card (hover the ticker) and the row's accessible name. The flame lights
 * on a fresh burst that holds. The warning chips (spike, spread, no quote, confidence, alert count)
 * stay words: they change what to do.
 */
const RocketRow = memo(function RocketRow({ row: r, marks, trigger, wire, onPick }: { row: RocketRowView; marks: RowMarks; trigger: number | null; wire: RocketRowWire | null; onPick: (symbol: string) => void }) {
  const g = useMemo(() => (wire ? rocketRowGlyphs(wire, r, marks) : null), [wire, r, marks]);
  const m = r.momentum;
  const b = r.burst;
  const v = useRowValues(r.symbol, () => onPick(r.symbol), g?.values ?? [], [r.source.label, m.label].join(" · "));
  // A live burst takes the accent edge; once it settles the row falls back to its momentum edge.
  const edge = b?.live ? "accent" : m.edge;
  return (
    <>
      <button
        type="button"
        {...v.row}
        aria-label={`${r.aria}. Load into the selected chart`}
        data-state={m.state}
        data-kind={r.source.kind}
        className={cn(
          // State changes crossfade (colours, edge, wash); reduced motion: instant.
          // Coarse pointers: tall enough that the star and the plan button keep 44 px each.
          "flex w-full cursor-pointer touch-manipulation flex-col gap-1 bg-bg-row px-2.5 py-2 text-left font-mono outline-none select-none pointer-coarse:min-h-22 transition-[background-color,box-shadow,opacity,color] duration-300 hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none",
          edge && EDGE[edge],
          m.state === "breaking_out" && "bg-primary/10",
          m.dimmed && "opacity-60",
        )}
      >
        <span className="flex min-w-0 items-center gap-1.5 pr-7">
          <Flame flame={marks.flame} />
          <span {...v.ticker} className="text-sm font-semibold">
            {r.symbol}
          </span>
          <span className="hidden text-[12.5px] text-muted-foreground tabular-nums @[13rem]/row:inline">{r.price}</span>
          <Glyph g={g?.change} />
          {r.fresh && <Glyph g={g?.fresh} testId="rocket-fresh" />}
          <Glyph g={g?.halted} />
          {/* Neutral (green belongs to the strict outcome here); the tail still says the last minute. */}
          <RowLine line={r.line} tail={marks.tail} trigger={marks.stage ? trigger : null} tone="text-muted-foreground" stretch className="ml-auto hidden w-18 shrink @[15.5rem]/row:block @xs/row:w-26" />
        </span>
        <RowLine line={r.line} tail={marks.tail} h={18} tone="text-muted-foreground" stretch className="w-full @[15.5rem]/row:hidden" />
        <MarksLine
          marks={marks}
          className="min-h-5 pr-7"
          extra={
            <>
              <Glyph g={g?.progress} />
              <Glyph g={g?.shelf} />
              {/* The momentum state is its shape (owner decision 4, 2026-12-06: the shapes replace
                  the word everywhere; it used to stay a word as the row's verdict). The name, since
                  when, provisional and the pullback note are its tooltip and accessible name. */}
              {g && <Glyph g={g.momentum} testId="rocket-state" className="transition-colors duration-300 motion-reduce:transition-none" />}
              <Glyph g={g?.race} testId="rocket-outcome" />
              {/* The anti-spike guard (owner, 2026-11-27): the row's latest alert fired far above
                  where the stock traded a minute earlier (still sent, only marked). First of the
                  chips: it is the one that changes what to do (wait for a pullback). */}
              <SpikeChip warning={r.spike} />
              {/* What the alert cost to trade when it fired (owner, 2026-11-19): last on the line,
                  so a chip arriving a moment after the row moves nothing before it. */}
              <SpreadChip spread={r.spread} />
              {/* No live quote when it fired (owner, 2026-11-22): in the spread chip's place (a row
                  has one or the other), arriving at the same moment. */}
              <NoQuoteChip warning={r.noQuote} />
              {/* Layer 2's tape mark and Layer 1's trend tag (owner pick 2026-12-08, Option B):
                  they arrive a moment after the spread, so they come after it. The exact numbers
                  are in the values card (hover the ticker, or hold on touch). */}
              <Glyph g={g?.tape} testId="rocket-tape" />
              <Glyph g={g?.trend} testId="rocket-trend" />
              {/* b-good-1's tag, 30 s after the alert (owner, 2026-11-22): after the spread, so its
                  late arrival moves nothing before it. */}
              <ConfidenceChip confidence={r.confidence} />
              {/* The stock's alerts today (owner, 2026-11-25, "Group repeat alerts"): last, for the
                  same reason as the chips before it. */}
              <AlertCountChip symbol={r.symbol} />
            </>
          }
        />
      </button>
      {v.overlay}
    </>
  );
});
