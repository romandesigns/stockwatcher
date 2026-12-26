import { formatEtTime, formatPrice } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { cn, ScrollArea } from "@stockwatcher/chart-web/ui";
import { buildupWithEta, haltRowGlyphs, haltSentence, pressureFreshnessLine, riskPhrase, type PressureCard, type PressureStatus } from "@stockwatcher/shared";
import { memo, useMemo } from "react";
import { Glyph } from "../glyphs/Glyph.tsx";
import { useRowValues } from "../glyphs/ValuesCard.tsx";
import { PressureGauge } from "./PressureGauge.tsx";
import { PanelGrip } from "./PanelGrip.tsx";

const hhmm = (ms: number) => formatEtTime(ms);
/** "$3.63": the band is an order price, so it reads as one. */
const dollars = (p: number) => `$${formatPrice(p)}`;

function changeText(pct: number): string {
  return `${pct >= 0 ? "+" : ""}${pct.toFixed(2)}%`;
}

/**
 * The dashboard's Halt watcher (owner, 2026-10-19; design canvas "Halt Watcher"; build-ups since
 * 2026-10-20: "observe for a rapid increasing amounting pressure that could potentially lead to a
 * halt", and no card when none is happening). The server's board (crates/server/src/pressure.rs):
 * only symbols whose one-sided pressure is rising fast while the price runs at its LULD band, at
 * most 6, usually none, so the panel is usually hidden (DashboardPanels: 0 items, no panel). It
 * reads the dashboard's own market (live by default, Settings → Data).
 *
 * A panel in the dashboard's bottom row since 2026-10-30 (it was a strip above the charts): one
 * compact one-line row per build-up (2026-12-06, "visual, not numeric"): the gauge filled with the
 * halt risk on the left (no number: an end dot marks the reading), then the ticker, the price
 * dimmed and the Δ bar, then the pressure rise as chevrons and the LULD band as a wall the price
 * dot closes in on. Under it, always visible, the order line: the wall glyph with the band price
 * and the time to it at this pace ("Upper band $3.63 · ~2 min", "↑ $3.63 · ~2 min" on a narrow
 * row; owner, 2026-11-03: time to place an order ahead of the halt, kept on the row 2026-12-06).
 * Laid out by the
 * panel's own width (container queries): one column, two once the panel is wide enough for two
 * rows side by side. It scrolls inside the panel. Pressing a row loads its ticker into the
 * selected chart (press and hold shows its values, with Copy ticker). A halted row keeps its frozen
 * risk on a grey arc and shows the amber pause glyph, its LULD pause draining as a ring.
 */
export function HaltWatcherView({ board, status, onPick }: { board: readonly PressureCard[]; status: PressureStatus; onPick: (symbol: string) => void }) {
  const freshness = pressureFreshnessLine(status, hhmm);
  return (
    <aside aria-labelledby="halt-watcher-title" data-panel="halt" className="@container/hw flex h-full min-h-0 min-w-0 flex-col gap-2 rounded-xl bg-card p-2.5">
      <div data-panel-header className="relative flex min-w-0 items-center gap-2 px-1">
        <PanelGrip />
        <Icon name="gauge" className="size-4 shrink-0 text-muted-foreground" />
        <h2 id="halt-watcher-title" className="panel-title shrink-0">
          Halt watcher
        </h2>
        <span role={freshness ? "status" : undefined} className={cn("truncate text-[11px]", freshness ? "text-warning" : "text-text-faint")}>{freshness || "Pressure toward a LULD band"}</span>
      </div>
      <ScrollArea className={cn("transition-opacity duration-200 motion-reduce:transition-none", !status.connected && "opacity-60")}>
        <ul className="m-0 grid list-none grid-cols-1 gap-1 p-0 @lg/hw:grid-cols-2">
          {board.map((c) => (
            <li key={c.symbol} className="@container/hwrow min-w-0">
              <GaugeRow card={c} onPick={onPick} stale={!status.connected} freshness={freshness} nowMs={(c.halt ? status.now : undefined) ?? status.asOf} />
            </li>
          ))}
        </ul>
      </ScrollArea>
    </aside>
  );
}

const GaugeRow = memo(function GaugeRow({ card, onPick, stale, freshness, nowMs }: { card: PressureCard; onPick: (symbol: string) => void; stale: boolean; freshness: string; nowMs: number | null }) {
  const halted = card.halt !== undefined;
  const phrase = riskPhrase(card);
  // A stale card's countdown would count from an old pace: the band only.
  const band = stale ? { ...card, toBandSecs: undefined } : card;
  const buildup = buildupWithEta(band, formatPrice);
  // "Visual, not numeric" (owner, 2026-12-06): the risk number is off the ring (decision 7), the
  // cue "+45 in 30s · 1.3% to LULD up" is the rise chevrons and the band wall. The band price with
  // the time to it at this pace (owner, 2026-11-03: the order price) stays on the row as the
  // second line, beside the wall (2026-12-06). A halt is the pause glyph with its pause draining
  // as a ring, and its band line without a countdown.
  const g = useMemo(() => haltRowGlyphs(stale ? { ...card, toBandSecs: undefined } : card, stale ? null : nowMs, hhmm, dollars), [card, stale, nowMs]);
  const v = useRowValues(card.symbol, () => onPick(card.symbol), g.values, "Halt watcher");
  return (
    <>
      <button
        type="button"
        {...v.row}
        aria-label={`${stale ? `${freshness}. Last known: ` : ""}${card.symbol} ${formatPrice(card.price)}, ${card.halt ? haltSentence(card.halt, hhmm) : `${changeText(card.changePct)} today`}, ${phrase}, ${buildup}. Load into the selected chart`}
        className="flex w-full cursor-pointer touch-manipulation items-center gap-2.5 bg-bg-row px-2 py-1.5 text-left outline-none select-none transition-colors duration-150 ease-out hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11 motion-reduce:transition-none"
      >
        <div className="w-10 shrink-0">
          <PressureGauge compact value={card.risk} side={card.side} halted={halted} stale={stale} label={`${stale ? `${freshness}. Last known: ` : halted ? "Halted. " : ""}${phrase}`} />
        </div>
        <div className="flex min-w-0 flex-1 flex-col gap-0.5 font-mono">
          <div className="flex min-w-0 items-center gap-1.5">
            {/* The ticker never truncates; on a narrow row the price gives way first. */}
            <span {...v.ticker} className="shrink-0 text-sm font-semibold">
              {card.symbol}
            </span>
            <span className="hidden text-[12.5px] text-muted-foreground tabular-nums @[15rem]/hwrow:inline">{formatPrice(card.price)}</span>
            <Glyph g={g.change} className="hidden @[11rem]/hwrow:inline-flex" />
            <span className={cn("ml-auto flex shrink-0 items-center gap-2 transition-opacity duration-200 motion-reduce:transition-none", stale && "opacity-60")}>
              <Glyph g={g.halted} />
              <Glyph g={g.pause} />
              <Glyph g={g.rise} />
            </span>
          </div>
          {/* The order line: what to act on, always visible (no countdown when halted or stale). */}
          <span data-testid="halt-band-line" className={cn("flex min-w-0 items-center gap-1.5 text-xs tabular-nums transition-colors duration-200 motion-reduce:transition-none", stale || halted ? "text-text-faint" : "text-foreground")}>
            <Glyph g={g.band} />
            <span className="truncate @[26rem]/hwrow:hidden">{g.bandText.short}</span>
            <span className="hidden truncate @[26rem]/hwrow:inline">{g.bandText.long}</span>
          </span>
        </div>
      </button>
      {v.overlay}
    </>
  );
});
