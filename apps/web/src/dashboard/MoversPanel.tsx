import { formatEtTime, formatPrice } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import {
  cn,
  Popover,
  PopoverContent,
  PopoverTrigger,
  ScrollArea,
  Tip,
  TOUCH_HIT_Y,
  ToggleGroup,
  ToggleGroupItem,
} from "@stockwatcher/chart-web/ui";
import {
  DEFAULT_MOVER_SORT,
  formatChangePct,
  GAINERS_PICK_LABEL,
  GAINERS_PICK_SHORT,
  GAINERS_PICKS,
  gainersRange,
  gainersView,
  liveSession,
  parseGainersPick,
  pickSession,
  type GainersPick,
  type MoversSessionKind,
  formatDollarVolume,
  MOVER_SORT_KEYS,
  MOVER_SORT_ICON,
  MOVER_SORT_LABEL,
  moverLine,
  moverRowGlyphs,
  moverRowMarks,
  sideTriangleGlyph,
  moversRows,
  nextMoverSort,
  parseMoverSort,
  rocketServerNow,
  rowRunner,
  runnersBySymbol,
  sortMovers,
  type MoverRowWire,
  type MoversList,
  type MoversState,
  type MoverSort,
  type MoverSortKey,
  type RocketRowWire,
  type RowRunnerWire,
  type RocketState,
} from "@stockwatcher/shared";
import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { StarButton } from "../favorites/StarButton.tsx";
import { Glyph } from "../glyphs/Glyph.tsx";
import { useRowValues } from "../glyphs/ValuesCard.tsx";
import { Reveal } from "./Reveal.tsx";
import { Flame, MarksLine, RowLine } from "./RowMarks.tsx";
import { PanelGrip } from "./PanelGrip.tsx";

const hhmm = (ms: number) => formatEtTime(ms);

export type MoversKind = "gainers" | "hot";

const TITLE: Record<MoversKind, string> = {
  gainers: "Top Gainers",
  hot: "Hot stocks",
};
/** What each list is, under its title (the definitions live in crates/server/src/movers.rs). */
const CAPTION: Record<MoversKind, string> = {
  gainers: "% today · $250K+",
  hot: "$ volume today",
};

const SORT_KEY = (kind: MoversKind) => `stockwatcher.moversSort.${kind}`;

/** The panel's sort, kept on this device (a screen preference, never synced). */
function readSort(kind: MoversKind): MoverSort {
  try {
    const raw = window.localStorage.getItem(SORT_KEY(kind));
    return raw ? parseMoverSort(JSON.parse(raw)) : DEFAULT_MOVER_SORT;
  } catch {
    return DEFAULT_MOVER_SORT;
  }
}

function writeSort(kind: MoversKind, s: MoverSort): void {
  try {
    window.localStorage.setItem(SORT_KEY(kind), JSON.stringify(s));
  } catch {
    // A private window: the choice lasts this session.
  }
}

function useMoverSort(
  kind: MoversKind,
): [MoverSort, (key: MoverSortKey) => void] {
  const [sort, setSort] = useState<MoverSort>(() =>
    typeof window === "undefined" ? DEFAULT_MOVER_SORT : readSort(kind),
  );
  const press = useCallback(
    (key: MoverSortKey) =>
      setSort((cur) => {
        const next = nextMoverSort(cur, key);
        writeSort(kind, next);
        return next;
      }),
    [kind],
  );
  return [sort, press];
}

const PICK_KEY = "stockwatcher.gainersSession";

/** The Top Gainers session pick, kept on this device like the sort (a screen preference, never synced). */
function readPick(): GainersPick {
  try {
    return parseGainersPick(window.localStorage.getItem(PICK_KEY));
  } catch {
    return "day";
  }
}

function writePick(p: GainersPick): void {
  try {
    window.localStorage.setItem(PICK_KEY, p);
  } catch {
    // A private window: the choice lasts this session.
  }
}

/**
 * The picked session, told to the movers channel (`setSession`) whenever it changes, so the
 * server sends that session's list (crates/server/src/movers.rs); "day" follows none.
 */
function useGainersPick(
  onSession: ((kind: MoversSessionKind | null) => void) | undefined,
  channelPick: MoversSessionKind | null,
): [GainersPick, (p: GainersPick) => void] {
  // Without a window (a static render) the channel's pick stands in for the stored one.
  const [pick, setPick] = useState<GainersPick>(() =>
    typeof window === "undefined" ? (channelPick ?? "day") : readPick(),
  );
  useEffect(() => {
    onSession?.(pickSession(pick));
  }, [onSession, pick]);
  const choose = useCallback((p: GainersPick) => {
    writePick(p);
    setPick(p);
  }, []);
  return [pick, choose];
}

/**
 * The Top Gainers session picker (owner, 2026-12-08: "a separate icon on the row with the filters
 * above, so when tapped it shows a popover where I can select the session I want displayed"; it
 * replaced the full-width Day / Night / Pre / Reg / After switch under the title). One cell beside
 * the sort control in its segmented look: the clock icon, the picked session's short label and the
 * good-green dot when that session is the one open now; raised while open, never accent. 44 px on
 * touch screens. The popover (shadcn on Base UI, anchored under the cell) lists the five picks.
 */
function SessionPicker({
  pick,
  state,
  onPick,
}: {
  pick: GainersPick;
  state: MoversState;
  onPick: (p: GainersPick) => void;
}) {
  const [open, setOpen] = useState(false);
  const live = liveSession(state);
  const isLive = pick !== "day" && pick === live;
  const what =
    pick === "day"
      ? "Day, change against the previous close"
      : `${GAINERS_PICK_LABEL[pick]}, ${gainersRange(state, pick)} ET`;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <span className="inline-flex shrink-0 rounded-[min(var(--radius-md),10px)] bg-card p-0.5">
        <PopoverTrigger
          data-session-picker={pick}
          aria-label={`Trading session: ${what}${isLive ? ", live now" : ""}`}
          className={cn(
            "relative inline-flex h-6 items-center justify-center gap-1 rounded-[min(var(--radius-md),12px)] px-1.5 text-xs font-medium text-foreground outline-none transition-colors hover:[&_svg]:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 data-popup-open:bg-bg-raised pointer-coarse:h-10 pointer-coarse:min-w-11 [&_svg]:size-3.5 [&_svg]:text-muted-foreground data-popup-open:[&_svg]:text-foreground",
            TOUCH_HIT_Y,
          )}
        >
          <Icon name="session" />
          <span>{GAINERS_PICK_SHORT[pick]}</span>
          {isLive && <span className="size-1.5 shrink-0 rounded-full bg-good" aria-hidden />}
        </PopoverTrigger>
      </span>
      <PopoverContent side="bottom" align="end" sideOffset={6} collisionPadding={8} className="w-56">
        <SessionList
          pick={pick}
          state={state}
          onPick={(p) => {
            onPick(p);
            setOpen(false);
          }}
        />
      </PopoverContent>
    </Popover>
  );
}

/**
 * The picker's list: Day, then the four sessions of the trading day in order, each with its ET
 * range; the live one dotted good-green, the picked one on the raised surface with an accent check
 * (the one accent). Exported for the static-render tests (a closed popover renders nothing).
 */
export function SessionList({
  pick,
  state,
  onPick,
}: {
  pick: GainersPick;
  state: MoversState;
  onPick: (p: GainersPick) => void;
}) {
  const live = liveSession(state);
  return (
    <div role="radiogroup" aria-label="Trading session" className="-m-2 flex flex-col gap-0.5">
      {GAINERS_PICKS.map((p) => {
        const on = p === pick;
        const isLive = p !== "day" && p === live;
        const range = gainersRange(state, p);
        const what = p === "day" ? "change against the previous close" : `${range} ET`;
        return (
          <button
            key={p}
            type="button"
            role="radio"
            aria-checked={on}
            data-session={p}
            aria-label={`${GAINERS_PICK_LABEL[p]}, ${what}${isLive ? ", live now" : ""}`}
            onClick={() => onPick(p)}
            className={cn(
              "flex min-h-8 w-full items-center gap-2 rounded-lg px-2 text-left text-xs font-medium outline-none hover:bg-bg-row focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11",
              on ? "bg-bg-raised text-foreground hover:bg-bg-raised" : "text-muted-foreground",
            )}
          >
            <span className="flex w-1.5 shrink-0 justify-center" aria-hidden>
              {isLive && <span className="size-1.5 rounded-full bg-good" />}
            </span>
            <span>{GAINERS_PICK_LABEL[p]}</span>
            <span className="ml-auto font-mono text-[10px] text-text-faint tabular-nums">{range}</span>
            <span className="flex w-3.5 shrink-0 justify-end [&_svg]:size-3.5" aria-hidden>
              {on && <Icon name="check" className="text-primary" />}
            </span>
          </button>
        );
      })}
    </div>
  );
}

const DIR_WORDS: Record<MoverSortKey, [string, string]> = {
  dv: ["most traded first", "least traded first"],
  chg: ["biggest move first", "smallest move first"],
  price: ["highest price first", "lowest price first"],
  symbol: ["A to Z", "Z to A"],
};

/**
 * The sort as a compact segmented control: one segment per key, the active one carrying a chevron
 * for its direction (down: the key's natural order, strongest first; up: reversed). Pressing the
 * active segment again flips it, so the group never ends up with nothing pressed.
 */
function SortControl({
  kind,
  sort,
  onPress,
}: {
  kind: MoversKind;
  sort: MoverSort;
  onPress: (key: MoverSortKey) => void;
}) {
  return (
    <ToggleGroup
      aria-label={`Sort ${TITLE[kind]}`}
      size="sm"
      spacing={0.5}
      variant="segmented"
      value={[sort.key]}
      onValueChange={(v) =>
        onPress((v[0] as MoverSortKey | undefined) ?? sort.key)
      }
      className="shrink-0"
    >
      {MOVER_SORT_KEYS.map((k) => {
        const on = sort.key === k;
        const words = DIR_WORDS[k][sort.dir === 1 ? 0 : 1];
        return (
          <Tip key={k} label={on ? `${MOVER_SORT_LABEL[k]}, ${words}` : `Sort by ${MOVER_SORT_LABEL[k]}`}>
            <ToggleGroupItem
              value={k}
              aria-label={
                on
                  ? `Sorted by ${MOVER_SORT_LABEL[k]}, ${words}. Press to reverse`
                  : `Sort by ${MOVER_SORT_LABEL[k]}`
              }
              className="h-6 gap-0.5 px-1.5 [&_svg]:size-3.5"
            >
              <Icon name={MOVER_SORT_ICON[k]} />
              {on && (
                <Icon
                  name={sort.dir === 1 ? "chevronDown" : "chevronUp"}
                  className="size-2.5!"
                />
              )}
            </ToggleGroupItem>
          </Tip>
        );
      })}
    </ToggleGroup>
  );
}

/**
 * Top Gainers, and Hot stocks as two sections, Bull and Bear (owner, 2026-10-30: "make the hot
 * stocks panel into two sections, bull and bear and I should be able to sort them. Also add a line
 * chart that constantly updates live based on each stock price action"). The lists are ranked on
 * the server once a tick for every client and pushed over the movers channel
 * (crates/server/src/movers.rs): the day's biggest % gainers with $250K+ behind them, and the
 * most traded names up and down on the day, all $0.10–$25 with at least 100 prints, 25 each.
 *
 * Each panel has its own sort (dollar volume by default, % change, price, ticker; press the active
 * key again to reverse it), kept on this device. Bull and Bear each show their count and scroll on
 * their own; a section with no rows closes (animated), and the panel hides when it has none.
 *
 * One compact row per name, in the other panels' row language: ticker, price and day change, the
 * live day line (the Favorites row chart: 30 s closes from 04:00 ET with the live price as its
 * end, the previous close dotted), the dollar volume; the flame, the Runners path and the last
 * minute's tail as marks. Rows are memoized on their wire object, which the channel keeps for a
 * row an update did not touch, so a frame re-renders only the rows it changed. Pressing a row
 * loads it into the selected chart (tap, then hold copies it). It takes its state, so tests need
 * no socket.
 *
 * Top Gainers by trading session (owner, 2026-12-02): the session picker on the sort row (a
 * popover since 2026-12-08, SessionPicker) picks Day (the
 * list as it always was, % against the previous close) or one session of the trading day
 * (overnight 20:00–04:00 ET, which belongs to the day it ends on; pre; regular; after), whose
 * list the server ranks from the session's first trade with its own volume and line
 * (crates/server/src/movers.rs). The pick is kept on this device; `onSession` tells the channel.
 */
export function MoversPanelView({
  kind,
  state,
  runners,
  onPick,
  onSession,
}: {
  kind: MoversKind;
  state: MoversState;
  runners?: RocketState;
  onPick: (symbol: string) => void;
  /** The movers channel's `setSession` (Top Gainers only). */
  onSession?: (kind: MoversSessionKind | null) => void;
}) {
  const id = `movers-${kind}-title`;
  const [sort, pressSort] = useMoverSort(kind);
  // The server's market clock (it re-renders this panel on each clock frame); without Runners
  // there is no path or flame to age.
  const nowMs = rocketServerNow(runners) ?? 0;
  const [pick, choosePick] = useGainersPick(
    kind === "gainers" ? onSession : undefined,
    state.pick,
  );
  const byRunner = useMemo(() => runnersBySymbol(runners), [runners]);
  const reconnecting = !state.connected && state.rows !== null;
  const gainers = kind === "gainers" ? gainersView(state, pick) : null;
  const section = (list: MoversList) =>
    sortMovers(moversRows(state, list), sort, list);
  return (
    <aside
      aria-labelledby={id}
      data-panel={kind}
      className="@container/movers flex h-full min-h-0 min-w-0 flex-col gap-2 rounded-xl bg-card p-2.5"
    >
      <div data-panel-header className="flex flex-wrap items-center gap-x-2 gap-y-1.5 px-1">
        <div className="relative flex min-w-0 flex-auto items-baseline gap-2">
          <PanelGrip className="-left-3" />
          <h2 id={id} className="panel-title shrink-0">
            {TITLE[kind]}
          </h2>
          <span
            className={cn(
              "truncate font-mono text-[11px] text-text-faint",
              gainers && pick !== "day" && "hidden @[23rem]/movers:inline",
            )}
          >
            {gainers ? gainers.caption : CAPTION[kind]}
          </span>
          {gainers && (
            <span className="ml-auto font-mono text-[11px] text-text-faint tabular-nums">
              {gainers.rows.length}
            </span>
          )}
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-1.5">
          <SortControl kind={kind} sort={sort} onPress={pressSort} />
          {gainers && (
            <SessionPicker pick={pick} state={state} onPick={choosePick} />
          )}
        </div>
      </div>
      {gainers && (
        // Closed (Day) it gives back the panel's gap; a wide panel has the caption in the header.
        <Reveal show={pick !== "day"} className={cn("@[23rem]/movers:hidden", pick === "day" && "-mt-2")}>
          <p className="m-0 truncate px-1 font-mono text-[11px] text-text-faint">
            {gainers.shortCaption}
          </p>
        </Reveal>
      )}
      {reconnecting && (
        <p
          className="m-0 flex items-center gap-1.5 px-1 text-[11px] text-warning"
          role="status"
        >
          <span className="size-1.5 rounded-full bg-warning" aria-hidden />
          Reconnecting · last known rows
        </p>
      )}
      <div
        className={cn(
          "flex min-h-0 flex-1 flex-col gap-2 transition-opacity duration-200 motion-reduce:transition-none @2xl/movers:flex-row",
          reconnecting && "opacity-60",
        )}
      >
        {gainers ? (
          gainers.note ? (
            <p className="m-0 px-1 text-xs text-muted-foreground" role="status">
              {gainers.note}
            </p>
          ) : (
            <MoverList
              label={
                pick === "day"
                  ? "Top Gainers"
                  : `Top Gainers, ${GAINERS_PICK_LABEL[pick]}`
              }
              rows={sortMovers(gainers.rows, sort, "gainers")}
              list="gainers"
              className="w-full"
              changeWord={gainers.changeWord}
              byRunner={byRunner}
              nowMs={nowMs}
              onPick={onPick}
            />
          )
        ) : (
          <>
            <MoverSection
              list="bull"
              rows={section("bull")}
              byRunner={byRunner}
              nowMs={nowMs}
              onPick={onPick}
            />
            <MoverSection
              list="bear"
              rows={section("bear")}
              byRunner={byRunner}
              nowMs={nowMs}
              onPick={onPick}
            />
          </>
        )}
      </div>
    </aside>
  );
}

const SECTION: Record<"bull" | "bear", { title: string }> = {
  bull: { title: "Bull" },
  bear: { title: "Bear" },
};

/**
 * One Hot stocks section: its title and count over its own scroll. It closes by its real size when
 * it has no rows. Stacked, the two share the panel's height by their content (the shorter keeps
 * its rows, the longer scrolls); side by side on a wide panel, half each.
 */
function MoverSection({
  list,
  rows,
  byRunner,
  nowMs,
  onPick,
}: {
  list: "bull" | "bear";
  rows: MoverRowWire[];
  byRunner: ReadonlyMap<string, RocketRowWire>;
  nowMs: number;
  onPick: (symbol: string) => void;
}) {
  const s = SECTION[list];
  const titleId = `movers-${list}-title`;
  return (
    <Reveal
      show={rows.length > 0}
      className={cn(
        // Wide (a fixed-height panel): half each, each scrolling its own rows; closing, it gives its
        // half to the other by flex-grow as it shrinks away. Stacked under the charts the panel is
        // as tall as its rows (to a cap), so the sections size by content and share the cap.
        "min-h-0 min-w-0 basis-auto @4xl/panel:basis-0 @2xl/movers:basis-0 transition-[grid-template-rows,flex-grow,opacity] duration-300 ease-out motion-reduce:transition-none",
        rows.length > 0 ? "grow" : "grow-0",
      )}
      innerClassName="flex flex-col gap-1.5"
    >
      <section
        aria-labelledby={titleId}
        data-section={list}
        className="flex min-h-0 flex-1 flex-col gap-1.5"
      >
        <div className="flex items-center gap-1.5 px-1">
          {/* Up / down triangles: Bull and Bear differ by shape, not only by green vs red. */}
          <Glyph g={sideTriangleGlyph(list)} tip={false} />
          <h3
            id={titleId}
            className="m-0 text-xs font-semibold text-muted-foreground"
          >
            {s.title}
          </h3>
          <span className="ml-auto font-mono text-[11px] text-text-faint tabular-nums">
            {rows.length}
          </span>
        </div>
        <MoverList
          label={s.title}
          rows={rows}
          list={list}
          byRunner={byRunner}
          nowMs={nowMs}
          onPick={onPick}
        />
      </section>
    </Reveal>
  );
}

function MoverList({
  label,
  rows,
  list,
  className,
  changeWord = "today",
  byRunner,
  nowMs,
  onPick,
}: {
  label: string;
  rows: MoverRowWire[];
  list: MoversList;
  /** The list's own box (Top Gainers fills a wide panel's row, as Bull and Bear share it). */
  className?: string;
  /** How the change reads: "today", or the session's ("in pre-market"). */
  changeWord?: string;
  byRunner: ReadonlyMap<string, RocketRowWire>;
  nowMs: number;
  onPick: (symbol: string) => void;
}) {
  return (
    <ScrollArea className={cn("min-h-0", className)}>
      <ol aria-label={label} className="m-0 flex list-none flex-col gap-1 p-0">
        {rows.map((r) => {
          const runner = rowRunner(r.runner, byRunner.get(r.symbol));
          return (
            <li key={r.symbol} className="@container/row relative">
              <MoverRowButton
                row={r}
                list={list}
                changeWord={changeWord}
                runner={runner}
                // Only a row joined to a Runners row has marks that age (its flame and path,
                // moverRowMarks); the others read the same at any clock, so a clock frame need not
                // re-render them (memo).
                nowMs={runner ? nowMs : 0}
                onPick={onPick}
              />
              {/* Beside the row, not in it (a button cannot hold a button). */}
              <StarButton
                symbol={r.symbol}
                className="absolute top-1/2 right-1 -translate-y-1/2"
              />
            </li>
          );
        })}
      </ol>
    </ScrollArea>
  );
}

const MoverRowButton = memo(function MoverRowButton({
  row: r,
  list,
  changeWord,
  runner,
  nowMs,
  onPick,
}: {
  row: MoverRowWire;
  list: MoversList;
  changeWord: string;
  runner: RowRunnerWire | undefined;
  nowMs: number;
  onPick: (symbol: string) => void;
}) {
  const price = r.price / 1_000_000;
  const m = useMemo(
    () => moverRowMarks(price, runner, nowMs, hhmm, r.day_line, r.tail_1m_pct),
    [price, runner, nowMs, r.day_line, r.tail_1m_pct],
  );
  // "Visual, not numeric" (owner, 2026-12-06): the change is the Δ bar, the dollar volume the
  // $-traded pills, HALTED the pause glyph; each exact value is on hover and in the values card.
  const g = useMemo(() => moverRowGlyphs(r, m, changeWord), [r, m, changeWord]);
  const v = useRowValues(r.symbol, () => onPick(r.symbol), g.values);
  const line = useMemo(() => moverLine(r), [r]);
  const change = formatChangePct(r.chg);
  const dollars = formatDollarVolume(r.dv);
  const shown = formatPrice(price);
  const tone = line?.tone === "critical" ? "text-critical" : "text-good";
  return (
    <>
      <button
        type="button"
        {...v.row}
        aria-label={`${r.symbol} ${shown}, ${change} ${changeWord}${r.pcb ? ` (${g.change.label})` : ""}, ${dollars} traded${r.halted ? ", halted" : ""}. Load into the selected chart`}
        data-flame={m.flame?.lit || undefined}
        data-list={list}
        className={cn(
          "flex w-full cursor-pointer touch-manipulation flex-col justify-center gap-1 bg-bg-row py-1.5 pr-9 pl-2.5 text-left font-mono outline-none select-none transition-colors duration-150 hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11 motion-reduce:transition-none",
          m.flame?.lit && "bg-bg-raised/60",
        )}
      >
        <span className="flex min-w-0 items-center gap-1.5">
          <Flame flame={m.flame} />
          <span {...v.ticker} className="text-sm font-semibold">
            {r.symbol}
          </span>
          {/* The one number a row keeps, dimmed; it goes first on a narrow row. */}
          <span className="hidden text-[12.5px] text-muted-foreground tabular-nums @[13rem]/row:inline">{shown}</span>
          <Glyph g={g.change} />
          <Glyph g={g.halted} />
          <RowLine
            line={line}
            tail={m.tail}
            label={`${dollars} traded ${changeWord}`}
            tone={tone}
            stretch
            className="ml-auto hidden w-18 shrink @[15.5rem]/row:block @xs/row:w-26"
          />
        </span>
        {/* A narrow row has no room beside the ticker: the line gets the row's full width. */}
        <RowLine line={line} tail={m.tail} h={18} tone={tone} stretch className="w-full @[15.5rem]/row:hidden" />
        <MarksLine marks={m} lead={<Glyph g={g.dollarVolume} />} />
      </button>
      {v.overlay}
    </>
  );
});
