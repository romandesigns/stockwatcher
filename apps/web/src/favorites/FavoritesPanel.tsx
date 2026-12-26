import { formatEtTime } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { cn, ScrollArea, Tip, TOUCH_HIT } from "@stockwatcher/chart-web/ui";
import { favoriteRowGlyphs, favoriteRowMarks, favoriteRows, rocketServerNow, runnersBySymbol, type FavoriteRowView, type FavoriteRowWire, type FavoritesState, type RocketState, type RowMarks } from "@stockwatcher/shared";
import { Flame, MarksLine, RowLine } from "../dashboard/RowMarks.tsx";
import { memo, useMemo, type KeyboardEvent } from "react";
import { Glyph } from "../glyphs/Glyph.tsx";
import { useRowValues } from "../glyphs/ValuesCard.tsx";
import { getAppStore } from "../state/store.ts";
import { StarButton } from "./StarButton.tsx";
import { PanelGrip } from "../dashboard/PanelGrip.tsx";


const hhmm = (ms: number) => formatEtTime(ms);

/**
 * The Favorites panel (owner, 2026-10-26: "a favorite panel where I can add stocks to keep an eye
 * on ... a live view of the chart price action and any other relevant information so I can be
 * fully informed before clicking on it"). One row per favorite in the owner's order: price and
 * day change, the day's line with the previous close as a dotted baseline, volume, RVOL, distance
 * from the high, the premarket high, and the context the server already has (today's Runners
 * entry, the pullback trigger and stop, the pillars and news, a halt). A row with no print for
 * five minutes says so and dims. Pressing a row loads its ticker into the selected chart (tap,
 * then hold copies it, as on every panel). The star takes it off; the arrows (or Alt+↑/↓ on the
 * row) move it. The list is synced, so another device's change lands here live.
 */
export function FavoritesPanelView({ list, state, onPick, runners }: { list: readonly string[]; state: FavoritesState; onPick: (symbol: string) => void; runners?: RocketState }) {
  const rows = useMemo(() => favoriteRows(list, state, hhmm).map((r) => r.view), [list, state]);
  // The lighter rows' marks (rowMarks.ts), joined to today's Runners row for the path and flame.
  // The Runners market clock (a replay's own day), else this panel's frame clock.
  const nowMs = rocketServerNow(runners) ?? state.t ?? 0;
  const marks = useMemo(() => {
    const byRunner = runnersBySymbol(runners);
    const bySymbol = new Map(state.rows?.map((r) => [r.symbol, r]) ?? []);
    return list.map((s) => {
      const w = bySymbol.get(s);
      return w ? { marks: favoriteRowMarks(w, byRunner.get(s), nowMs, hhmm), trigger: w.levels?.trigger ?? null, wire: w } : null;
    });
  }, [list, state, runners, nowMs]);
  const reconnecting = !state.connected && state.rows !== null;
  return (
    <aside aria-labelledby="favorites-title" className="@container/fav flex min-h-0 min-w-0 flex-col gap-2 rounded-xl bg-card p-2.5">
      <div data-panel-header className="relative flex items-center gap-2 px-1">
        <PanelGrip />
        <h2 id="favorites-title" className="panel-title">
          Favorites
        </h2>
        <span className="font-mono text-[11px] text-text-faint">{list.length}</span>
      </div>
      {reconnecting && (
        <p className="m-0 flex items-center gap-1.5 px-1 text-[11px] text-warning" role="status">
          <span className="size-1.5 rounded-full bg-warning" aria-hidden />
          Reconnecting · last known rows
        </p>
      )}
      <ScrollArea className={cn("transition-opacity duration-200 motion-reduce:transition-none", reconnecting && "opacity-60")}>
        <ul className="m-0 flex list-none flex-col gap-1 p-0">
          {list.map((symbol, i) => (
            <li key={symbol} className="group @container/row relative">
              <FavoriteRow symbol={symbol} row={rows[i] ?? null} marks={marks[i]?.marks ?? null} trigger={marks[i]?.trigger ?? null} wire={marks[i]?.wire ?? null} onPick={onPick} />
              <RowControls symbol={symbol} first={i === 0} last={i === list.length - 1} />
            </li>
          ))}
        </ul>
      </ScrollArea>
    </aside>
  );
}

const move = (symbol: string, delta: number) => getAppStore().getState().moveFavorite(symbol, delta);

/** Move up, move down (shown on hover or focus with a mouse, always on touch) and the star. */
function RowControls({ symbol, first, last }: { symbol: string; first: boolean; last: boolean }) {
  const reveal = "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 transition-opacity duration-150 motion-reduce:transition-none";
  return (
    <div className="absolute top-1.5 right-1.5 flex items-center gap-0.5">
      <MoveButton label={`Move ${symbol} up`} icon="chevronUp" disabled={first} onClick={() => move(symbol, -1)} className={reveal} />
      <MoveButton label={`Move ${symbol} down`} icon="chevronDown" disabled={last} onClick={() => move(symbol, 1)} className={reveal} />
      <StarButton symbol={symbol} quiet />
    </div>
  );
}

function MoveButton({ label, icon, disabled, onClick, className }: { label: string; icon: "chevronUp" | "chevronDown"; disabled: boolean; onClick: () => void; className?: string }) {
  return (
    <Tip label={label}>
      <button
        type="button"
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
        className={cn(
          "relative inline-grid size-7 place-items-center rounded-md text-text-faint outline-none hover:bg-bg-raised hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-0 [&_svg]:size-3",
          TOUCH_HIT,
          className,
        )}
      >
        <Icon name={icon} />
      </button>
    </Tip>
  );
}

/**
 * One favorite (owner, 2026-12-06, "visual, not numeric"): ticker, the price dimmed and the Δ bar
 * with the day line (its tooltip and the values card add the volume, the distance from the high
 * and the premarket high), then the marks line. A stale row dims and shows the slashed empty ring
 * (the exact "last trade 12m ago" is its tooltip).
 */
const FavoriteRow = memo(function FavoriteRow({ symbol, row: r, marks: m, trigger, wire, onPick }: { symbol: string; row: FavoriteRowView | null; marks: RowMarks | null; trigger: number | null; wire: FavoriteRowWire | null; onPick: (symbol: string) => void }) {
  const g = useMemo(() => favoriteRowGlyphs(wire, r, m), [wire, r, m]);
  const v = useRowValues(symbol, () => onPick(symbol), g.values, "Favorite");
  const onKeyDown = (e: KeyboardEvent) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    move(symbol, e.key === "ArrowUp" ? -1 : 1);
  };
  const facts = r ? [r.volume && `${r.volume} volume`, r.fromHigh, r.pmHigh].filter(Boolean).join(" · ") : "";
  const tone = r?.line?.tone === "critical" ? "text-critical" : "text-good";
  return (
    <>
      <button
        type="button"
        {...v.row}
        onKeyDown={onKeyDown}
        aria-label={`${r?.aria || symbol}. Load into the selected chart. Alt and arrow keys move it`}
        data-flame={m?.flame?.lit || undefined}
        className={cn(
          "flex w-full cursor-pointer touch-manipulation flex-col gap-1.5 bg-bg-row py-2 pr-2.5 pl-2.5 text-left font-mono outline-none select-none transition-[background-color,opacity] duration-150 hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none",
          m?.flame?.lit && "bg-bg-raised/60",
          r?.stale && "opacity-60",
        )}
      >
        <span className="flex min-w-0 items-center gap-1.5 pr-22">
          <Flame flame={m?.flame ?? null} />
          <span {...v.ticker} className="text-sm font-semibold">
            {symbol}
          </span>
          {r && !r.empty && <span className="hidden text-[12.5px] text-muted-foreground tabular-nums @[13rem]/row:inline">{r.price}</span>}
          <Glyph g={g.change} />
          <Glyph g={g.halted} />
          {r && !r.empty && <RowLine line={r.line} tail={m?.tail ?? null} trigger={m?.stage ? trigger : null} label={facts} tone={tone} stretch className="ml-auto hidden w-18 shrink @[17rem]/row:block @sm/fav:w-28" />}
        </span>
        {r && !r.empty && <RowLine line={r.line} tail={m?.tail ?? null} h={18} tone={tone} stretch className="w-full @[17rem]/row:hidden" />}
        {!r ? (
          <span className="font-sans text-xs text-text-faint">Loading…</span>
        ) : r.empty ? (
          <span className="font-sans text-xs text-text-faint">No trades today yet</span>
        ) : (
          m && <MarksLine marks={m} extra={<Glyph g={g.stale} testId="favorite-stale" />} />
        )}
      </button>
      {v.overlay}
    </>
  );
});
