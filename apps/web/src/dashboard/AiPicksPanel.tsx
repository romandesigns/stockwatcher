import { cn, ScrollArea, Tip, Tooltip, TooltipContent, TooltipTrigger } from "@stockwatcher/chart-web/ui";
import {
  AI_CARD_ROWS,
  aiBucketLabel,
  aiCheck,
  aiChgTone,
  aiCountsLine,
  aiFact,
  aiFill,
  aiMarkTone,
  aiPct,
  aiPrice,
  aiSignedPct,
  aiSpark,
  type AiCalibWire,
  type AiPanelMessage,
  type AiPickWire,
  type AiState,
} from "@stockwatcher/shared";
import { memo, type ReactNode } from "react";
import { StarButton } from "../favorites/StarButton.tsx";
import { useTickerPress } from "../lib/useTickerPress.ts";
import { PanelGrip } from "./PanelGrip.tsx";

/** How many rows the panel has to show: 1 while the server has a live panel (picks or the empty note), else 0 (hidden). */
export function aiItemCount(s: AiState): number {
  return s.available && s.panel?.live ? Math.max(1, s.panel.top?.length ?? 0) : 0;
}

// Two-tone glyphs (one colour; the secondary layer at 40 %), the same drawings as the phone's
// (apps/mobile/src/ai/parts.tsx), one per reason id the server sends (shared/ai.ts AI_REASON_IDS).
type Layer = { d: string; dim?: boolean; fill?: boolean };
const dot = (cx: number, cy: number, r: number) => `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0z`;
const REASON_ICONS: Record<string, Layer[]> = {
  volume: [{ d: "M4 13v-3M8 13V8", dim: true }, { d: "M12 13V4" }],
  momentum: [{ d: "M2.5 4.5h10M2.5 8h7", dim: true }, { d: "M2.5 11.5h6" }, { d: dot(12, 11.5, 1.6), fill: true }],
  trend: [{ d: "M2 13.5 6 9l3 2 5-6V13.5z", dim: true, fill: true }, { d: "M2 13.5 6 9l3 2 5-6" }],
  highs: [{ d: "M3 2.5h10", dim: true }, { d: "M8 13.5V6M5 9l3-3 3 3" }],
  gap: [{ d: "M2.5 9.5h4v4h-4z", dim: true, fill: true }, { d: "M9.5 2.5h4v5h-4z" }],
  history: [{ d: "M8 5.5V8l2 1.5", dim: true }, { d: "M3 8a5 5 0 1 0 1.5-3.6M3 2.5v2.5h2.5" }],
  time: [{ d: dot(8, 8, 5.5), dim: true }, { d: "M8 5v3h2.5" }],
};
const REASON_FALLBACK: Layer[] = [{ d: dot(8, 8, 5.5), dim: true, fill: true }, { d: dot(8, 8, 2), fill: true }];
const SPARKLE: Layer[] = [{ d: "M12.5 2v3M11 3.5h3", dim: true }, { d: "M7 3.5 8.2 7.8 12.5 9 8.2 10.2 7 14.5 5.8 10.2 1.5 9 5.8 7.8z", fill: true }];
const INFO: Layer[] = [{ d: dot(8, 8, 6), dim: true, fill: true }, { d: "M8 7.2v4M8 4.8v.1" }];

function Glyph({ layers, className }: { layers: Layer[]; className?: string }) {
  return (
    <svg viewBox="0 0 16 16" aria-hidden className={cn("size-3.5 shrink-0", className)}>
      {layers.map((l, i) => (
        <path
          key={i}
          d={l.d}
          opacity={l.dim ? 0.4 : undefined}
          fill={l.fill ? "currentColor" : "none"}
          stroke={l.fill ? "none" : "currentColor"}
          strokeWidth={1.5}
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      ))}
    </svg>
  );
}

// The shared tones (shared/ai.ts) as this app's tokens.
const CHG_TONE = { good: "text-good", critical: "text-critical", neutral: "text-muted-foreground" } as const;
const MARK_TONE = { good: "bg-good", critical: "bg-critical", neutral: "bg-bg-raised" } as const;

/** The price path around the pick: the lead-in and everything since, up green, down red. */
function Spark({ pick }: { pick: AiPickWire }) {
  const { points } = aiSpark(pick);
  const w = 80;
  const h = 28;
  if (points.length < 2) return <span aria-hidden className="hidden h-7 w-20 @[25rem]/ai:block" />;
  const lo = Math.min(...points);
  const hi = Math.max(...points);
  const xy = points.map((v, i) => `${((i * w) / (points.length - 1)).toFixed(1)},${(h - 3 - ((v - lo) / (hi - lo || 1)) * (h - 6)).toFixed(1)}`).join(" ");
  const up = points[points.length - 1]! >= points[0]!;
  return (
    <svg viewBox={`0 0 ${w} ${h}`} aria-hidden className={cn("hidden h-7 w-20 @[25rem]/ai:block", up ? "text-good" : "text-critical")}>
      <polygon points={`0,${h} ${xy} ${w},${h}`} fill="currentColor" opacity={0.1} />
      <polyline points={xy} fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinejoin="round" />
    </svg>
  );
}

/** The hover card: the exact values behind the row and what the model's odds meant lately. */
function PickCard({ pick }: { pick: AiPickWire }) {
  return (
    <div className="flex w-72 flex-col gap-0.5 p-1.5 text-xs">
      <p className="m-0 flex items-baseline justify-between font-mono text-sm font-bold">
        <span>
          {pick.symbol} {aiPrice(pick.last ?? pick.price)}
        </span>
        <span className={cn("text-xs font-medium", CHG_TONE[aiChgTone(pick.chg)])}>{aiSignedPct(pick.chg)}</span>
      </p>
      <Kv label="Odds of +10% before −5%" value={aiPct(pick.prob)} />
      {pick.facts.map((f) => (
        <Kv key={f.id} label={f.label} value={aiFact(f)} />
      ))}
      {pick.reasons.length > 0 && <Kv label="Why" value={pick.reasons.map((r) => r.label).join(", ")} plain />}
      {pick.calib_note && <p className="m-0 mt-1.5 text-[11px] leading-snug text-text-faint">{pick.calib_note}</p>}
    </div>
  );
}

const Kv = ({ label, value, plain }: { label: string; value: string; plain?: boolean }) => (
  <p className="m-0 flex justify-between gap-3 py-1 text-muted-foreground">
    <span>{label}</span>
    <b className={cn("text-right text-foreground", plain ? "font-normal" : "font-mono font-semibold tabular-nums")}>{value}</b>
  </p>
);

const PickRow = memo(function PickRow({ pick, rank, onPick }: { pick: AiPickWire; rank: number; onPick: (s: string) => void }) {
  const press = useTickerPress(pick.symbol, () => onPick(pick.symbol));
  const top = rank === 1;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <li
            data-ai-row={pick.symbol}
            className={cn(
              "relative grid grid-cols-[minmax(0,1fr)_3.5rem_1.75rem] items-center gap-3 rounded-lg px-3 py-2.5 @[25rem]/ai:grid-cols-[0.75rem_minmax(0,1fr)_5rem_5rem_1.75rem]",
              top ? "bg-bg-raised" : "bg-bg-row",
            )}
          />
        }
      >
        {top && <span aria-hidden className="absolute inset-y-2.5 left-0 w-[3px] rounded-full bg-primary" />}
        <span className="hidden font-mono text-xs text-text-faint @[25rem]/ai:block">{rank}</span>
        <div className="min-w-0">
          <button
            type="button"
            {...press}
            className="flex min-w-0 max-w-full items-baseline gap-1.5 rounded text-left font-mono outline-none select-none [touch-action:manipulation] pointer-coarse:min-h-11 hover:underline focus-visible:ring-2 focus-visible:ring-ring"
          >
            <span className="text-[15px] font-bold">{pick.symbol}</span>
            <span className="text-[15px] font-semibold tabular-nums">{aiPrice(pick.last ?? pick.price)}</span>
            <span className={cn("truncate text-[13px] font-medium tabular-nums", CHG_TONE[aiChgTone(pick.chg)])}>{aiSignedPct(pick.chg)}</span>
          </button>
          {pick.reasons.length > 0 && (
            <div className="mt-1 flex gap-1.5 text-muted-foreground">
              {pick.reasons.slice(0, 3).map((r) => (
                <span key={r.id} aria-label={r.label} className={cn("inline-grid size-[22px] place-items-center rounded-md", top ? "bg-bg-row" : "bg-card")}>
                  <Glyph layers={REASON_ICONS[r.id] ?? REASON_FALLBACK} />
                </span>
              ))}
            </div>
          )}
        </div>
        <div className="flex flex-col gap-1.5">
          <span className="text-[11px] text-text-faint">odds</span>
          <span className={cn("h-1.5 overflow-hidden rounded-full", top ? "bg-bg-row" : "bg-card")}>
            <i className={cn("block h-full rounded-full", top ? "bg-primary" : "bg-muted-foreground")} style={{ width: `${aiFill(pick.prob) * 100}%` }} />
          </span>
        </div>
        <Spark pick={pick} />
        <StarButton symbol={pick.symbol} />
      </TooltipTrigger>
      <TooltipContent side="left" align="start" sideOffset={10} className="max-w-none rounded-xl p-2">
        <PickCard pick={pick} />
      </TooltipContent>
    </Tooltip>
  );
});

/**
 * What the AI said against what happened: two bars on one scale, above the picks, so its odds are
 * never read without their record. The figures are the server's (ai.panel `check`).
 */
function CheckBars({ panel }: { panel: AiPanelMessage }) {
  const c = aiCheck(panel);
  if (!c) return null;
  return (
    <section aria-label={`The AI said ${aiPct(c.said)}, it happened ${aiPct(c.happened)}. ${c.caption}`} className="flex flex-col gap-2 rounded-lg bg-bg-row p-3">
      <CheckBar label="AI said" value={c.said} fill="bg-muted-foreground/55" />
      <CheckBar label="Happened" value={c.happened} fill="bg-foreground" />
      <p className="m-0 font-mono text-[11px] text-text-faint tabular-nums">{c.caption}</p>
    </section>
  );
}

const CheckBar = ({ label, value, fill }: { label: string; value: number; fill: string }) => (
  <div className="grid grid-cols-[4rem_minmax(0,1fr)_2.75rem] items-center gap-2.5 text-xs text-muted-foreground">
    <span>{label}</span>
    <span className="h-2.5 overflow-hidden rounded-full bg-card">
      <i className={cn("block h-full rounded-full", fill)} style={{ width: `${value * 100}%` }} />
    </span>
    <b className="text-right font-mono text-sm text-foreground tabular-nums">{aiPct(value)}</b>
  </div>
);

/** One calibration column: the fill is what happened, the line what the model said. */
function CalibCol({ c }: { c: AiCalibWire }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5 text-center text-[10.5px] text-text-faint">
      <b className="font-mono text-xs text-foreground tabular-nums">{c.n > 0 ? aiPct(c.happened) : "—"}</b>
      <div className="relative h-14 overflow-hidden rounded-[5px] bg-card" aria-hidden>
        <i className="absolute inset-x-0 bottom-0 rounded-[5px] bg-muted-foreground/55" style={{ height: `${aiFill(c.happened) * 100}%` }} />
        {c.said !== null && <u className="absolute inset-x-[3px] h-0.5 rounded-full bg-foreground" style={{ bottom: `calc(${aiFill(c.said) * 100}% - 1px)` }} />}
      </div>
      <span className="truncate">{aiBucketLabel(c)}</span>
    </div>
  );
}

function Track({ panel }: { panel: AiPanelMessage }) {
  const t = panel.track;
  const marks = panel.week?.marks ?? [];
  const counts = aiCountsLine(panel.week?.counts);
  if (!t && marks.length === 0) return null;
  return (
    <section aria-label="Track record" className="flex flex-col gap-2.5 rounded-lg bg-bg-row p-3">
      {t && (
        <>
          <h3 className="m-0 flex items-baseline justify-between gap-2 text-xs font-semibold text-muted-foreground">
            Track record: when it said X, it happened
            <span className="shrink-0 font-normal text-text-faint">
              last {t.of} sessions{t.sessions < t.of ? ` (${t.sessions} so far)` : ""}
            </span>
          </h3>
          <div className="grid grid-cols-5 gap-2.5">
            {t.calib.map((c) => (
              <CalibCol key={c.lo} c={c} />
            ))}
          </div>
          <div className="flex gap-3.5 text-[10.5px] text-text-faint" aria-hidden>
            <span className="flex items-center gap-1.5">
              <u className="inline-block h-0.5 w-3 bg-foreground" />
              what it said
            </span>
            <span className="flex items-center gap-1.5">
              <i className="inline-block size-2.5 rounded-[3px] bg-muted-foreground/55" />
              what happened
            </span>
          </div>
        </>
      )}
      {(marks.length > 0 || counts) && (
        <div className="flex flex-col gap-1.5" aria-label={`This week: ${counts}`}>
          <div className="flex items-center gap-1.5 text-[11px] text-text-faint">
            <span className="w-16 shrink-0">This week</span>
            <span className="flex flex-wrap gap-[5px]">
              {marks.map((m, i) => (
                <span key={i} className={cn("size-3 rounded-[3px]", MARK_TONE[aiMarkTone(m)])} />
              ))}
            </span>
          </div>
          {counts && <p className="m-0 font-mono text-[11px] text-text-faint tabular-nums">{counts}</p>}
        </div>
      )}
    </section>
  );
}

function Header({ id, panel }: { id: string; panel: AiPanelMessage }) {
  const m = panel.model;
  return (
    <div className="flex flex-col gap-1.5 px-1">
      <div data-panel-header className="relative flex min-w-0 items-center gap-2">
        <PanelGrip className="-left-3" />
        <Glyph layers={SPARKLE} className="size-4 text-[color-mix(in_srgb,var(--primary)_62%,var(--foreground))]" />
        <h2 id={id} className="panel-title shrink-0">
          AI picks
        </h2>
        <span className="inline-flex h-[22px] items-center rounded-md bg-bg-row px-2 text-[11.5px] font-medium text-muted-foreground">Beta</span>
        {m.label && (
          <Tip label={m.tooltip ?? "AI model version: goes up by one each time it upgrades itself"}>
            <button type="button" className="rounded px-0.5 font-mono text-[11.5px] text-text-faint outline-none focus-visible:ring-2 focus-visible:ring-ring">
              {m.label}
            </button>
          </Tip>
        )}
        <span className="ml-auto hidden truncate font-mono text-[11.5px] text-text-faint @sm/ai:inline">+10% before −5% · 30 min</span>
      </div>
      {m.line && (
        <p className="m-0 flex min-w-0 items-baseline gap-2 font-mono text-[11px] leading-snug text-text-faint">
          <span aria-hidden className={cn("size-1.5 shrink-0 -translate-y-px rounded-full", m.rolled_back ? "bg-warning" : "bg-good")} />
          <span className="min-w-0">{m.line}</span>
        </p>
      )}
    </div>
  );
}

/**
 * AI picks (owner, approved design 2026-12-16; C:\wavystack\outputs\stockwatcher-ai-panel\design):
 * the frozen b-good-2 model's (or its automatic successor's) top five stocks right now, ranked by
 * the odds it gives each of +10% before −5% within 30 minutes. Everything is computed and pushed
 * by the server (crates/server/src/ai/panel.rs); this only lays it out. Two bars on top say what
 * the AI said and what happened; a row shows its odds as a bar only. Hovering a row shows the
 * exact values and how often the model's odds came true lately; the track record compares what
 * it said with what happened over the last 20 sessions. Live market only: replay never shows it.
 * Laid out by its own width (`@container/ai`): rank and sparkline drop out when narrow.
 */
export function AiPicksPanelView({ state, onPick }: { state: AiState; onPick: (symbol: string) => void }) {
  const id = "ai-title";
  const panel = state.panel;
  if (!panel) return null;
  const top = (panel.top ?? []).slice(0, AI_CARD_ROWS);
  const stale = !state.connected;
  let body: ReactNode;
  if (top.length === 0) {
    body = (
      <div className="flex flex-col items-center gap-2 px-2.5 py-6 text-center text-muted-foreground" role="status">
        <Glyph layers={INFO} className="size-4" />
        <b className="text-sm text-foreground">{panel.empty?.text ?? "No edge right now"}</b>
        <span className="text-xs">{panel.empty?.why ?? ""}</span>
      </div>
    );
  } else {
    body = (
      <ul aria-label="AI picks" className="m-0 flex list-none flex-col gap-1.5 p-0">
        {top.map((p, i) => (
          <PickRow key={`${p.symbol}:${p.at_ns}`} pick={p} rank={i + 1} onPick={onPick} />
        ))}
      </ul>
    );
  }
  return (
    <aside aria-labelledby={id} data-panel="ai" className="@container/ai flex h-full min-h-0 min-w-0 flex-col gap-3 rounded-xl bg-card p-3">
      <Header id={id} panel={panel} />
      <ScrollArea className={cn("min-h-0 flex-1 transition-opacity duration-200 motion-reduce:transition-none", stale && "opacity-60")} viewportClassName="h-full">
        <div className="flex flex-col gap-3.5">
          <CheckBars panel={panel} />
          {body}
          <Track panel={panel} />
          <p className="m-0 flex items-center gap-1.5 px-1 text-[11px] text-text-faint">
            <Glyph layers={INFO} />
            Ranks what's moving; not a profit promise.
          </p>
        </div>
      </ScrollArea>
    </aside>
  );
}
