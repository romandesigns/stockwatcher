import {
  alertDots,
  alertJumpScope,
  alertLabel,
  alertsForSymbol,
  formatDayKey,
  formatEtDate,
  formatEtTime,
  formatSymbolCount,
  nextAlert,
  prevAlert,
  REPLAY_ALERT_COLOR,
  REPLAY_SPEEDS,
  replaySpeedLabel,
  SCRUBBER_BARS,
  SCRUBBER_TICK_HOURS,
  scrubberBars,
  scrubberFraction,
  scrubberSegments,
  scrubberSpan,
  scrubberTicks,
  sessionProgress,
  type AlertDot,
  type Candle,
  type Clock,
  type ReplayAlert,
  type ReplayDayOption,
  type ReplayScope,
  type ScrubberSegment,
  type SessionBand,
} from "@stockwatcher/chart-core";
import { useCallback, useMemo, useState, type ReactNode } from "react";
import { Icon } from "./Icon.tsx";
import { ReplayScrubber, SESSION_LINE } from "./ReplayScrubber.tsx";
import { Button } from "./ui/button.tsx";
import { Dialog, DialogClose, DialogContent, DialogTitle } from "./ui/dialog.tsx";
import { DropdownMenu, DropdownMenuContent, DropdownMenuLabel, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuSeparator, DropdownMenuTrigger } from "./ui/dropdown-menu.tsx";
import { ScrollArea } from "./ui/scroll-area.tsx";
import { ToggleGroup, ToggleGroupItem } from "./ui/toggle-group.tsx";
import { cn, TOUCH_HIT } from "./ui/utils.ts";

export interface ReplayPlayerProps {
  clock: Clock | null;
  onPlayPause: (play: boolean) => void;
  /**
   * The play state a press asked for, shown until the server's clock agrees (chart-core
   * `shownPlay`); without it the button shows `clock.playing`.
   */
  play?: { playing: boolean; pending: boolean };
  onSpeedChange: (speed: number) => void;
  /** Jump the replay (`replay.control {action: "seek"}`); the server rebuilds and resends. */
  onSeek: (t: number) => void;
  /** The replay day's session bands (chart-core sessionBands). */
  bands: readonly SessionBand[];
  /** What feeds the volume histogram: the shown chart's candles. */
  candles: readonly Pick<Candle, "t" | "v">[];
  /** The shown ticker and its last price (formatted), for the ticker button. */
  symbol: string;
  price: string;
  /** The ticker button: opens the ticker search, whose pick replaces the chart. */
  onTickerClick: () => void;
  /** Every Runners entry of the replay day (GET /api/replay/alerts), all tickers. */
  alerts?: readonly ReplayAlert[];
  /** An "any ticker" alert jump also opens that ticker (see chart-core alertJumpScope). */
  onOpenTicker?: (symbol: string) => void;
  /** The archive days the server can switch to; with none the date is plain text. */
  days?: readonly ReplayDayOption[];
  /** The day being replayed, "YYYY-MM-DD". */
  day?: string | null;
  onDayChange?: (day: string) => void;
  /** The day menu opened or closed; opening is the moment to refresh `days`. */
  onDayMenuOpenChange?: (open: boolean) => void;
  /**
   * A picked day the server is still switching to: the whole-market rebuild takes a minute or
   * two, and without this the menu closed on the old date as if the pick was ignored (owner,
   * 2026-10-23). The date reads "Loading Oct 22…" until `day` becomes it.
   */
  pendingDay?: string | null;
  /**
   * Replay only the charts' stocks (`chart`, quick: a day or a stock starts in moments) or the
   * whole market (`market`, every panel, a minute or more per day). Chosen in the day menu; with
   * no handler (an older server) the menu has no such choice.
   */
  onScopeChange?: (scope: ReplayScope) => void;
  /**
   * Practice is stopped: the header shows only the button that opens the dialog, and the dialog
   * ends in Start. Otherwise (playing or paused) the button's place is the player's.
   */
  stopped: boolean;
  /** Stop: pauses the replay where it is. The place in the day and the account stay. */
  onStop: () => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Beside the dialog's close button (the page's "About practice" note). */
  about?: ReactNode;
  /** The dialog's body is phone-width: short labels and fewer ticks. */
  narrow?: boolean;
  /** Fill the row (the phone's own line) instead of the header's fixed widths. */
  wide?: boolean;
  className?: string;
}

/** The day menu's mode rows (ReplayBarProps.onScopeChange). */
const SCOPE_OPTIONS: readonly { value: ReplayScope; label: string; hint: string }[] = [
  { value: "chart", label: "This stock", hint: "starts at once" },
  { value: "market", label: "Whole market", hint: "every panel" },
];

function DayButton({ day, days, onDayChange, onOpenChange, onScopeChange, pendingDay, clock, className }: { day: string | null | undefined; days?: readonly ReplayDayOption[]; onDayChange?: (day: string) => void; onOpenChange?: (open: boolean) => void; onScopeChange?: (scope: ReplayScope) => void; pendingDay?: string | null; clock: Clock | null; className: string }) {
  const chip = cn("inline-flex shrink-0 items-center gap-2 rounded-[10px] bg-secondary px-3 text-[13px] text-foreground", className);
  const current = days?.find((d) => d.value === day);
  // The server's own word first: it covers a switch or seek made from another device or by the MCP.
  const loading = clock?.loading?.day ?? (pendingDay && pendingDay !== day ? pendingDay : null);
  const live = clock?.mode === "live";
  const scope = clock?.scope;
  const quick = scope === "chart";
  if (!clock || live || !day || !days?.length || !onDayChange) {
    // Nothing to pick (live, an older server): the date as a quiet chip.
    const text = day ? (current?.label ?? formatDayKey(day)) : clock ? formatEtDate(clock.now) : "—";
    return (
      <span className={cn(chip, "text-muted-foreground")} aria-label={`Replay date ${current?.longLabel ?? text}`}>
        <Icon name="calendar" />
        {text}
      </span>
    );
  }
  return (
    <DropdownMenu onOpenChange={(open) => onOpenChange?.(open)}>
      <DropdownMenuTrigger
        aria-label={`${loading ? `Replay day ${current?.longLabel ?? formatDayKey(day)}, loading ${formatDayKey(loading)}` : `Replay day ${current?.longLabel ?? formatDayKey(day)}`}${quick ? ", this stock only" : ""}, change`}
        className={cn(chip, "relative cursor-pointer outline-none transition-colors duration-150 hover:bg-bg-raised focus-visible:ring-2 focus-visible:ring-ring data-popup-open:bg-bg-raised", TOUCH_HIT)}
      >
        <Icon name="calendar" />
        {loading ? <span className="motion-safe:animate-pulse">Loading {formatDayKey(loading)}…</span> : <span className="tabular-nums">{current?.label ?? formatDayKey(day)}</span>}
        {quick && <span className="text-[11px] text-muted-foreground">1 stock</span>}
        <span className="flex-1" />
        <Icon name="chevronDown" width={12} height={12} className="text-muted-foreground" />
      </DropdownMenuTrigger>
      <DropdownMenuContent side="bottom" align="start" aria-label="Replay day" className="min-w-56">
        <DropdownMenuRadioGroup value={day} onValueChange={(v) => typeof v === "string" && v !== day && onDayChange(v)}>
          <DropdownMenuLabel>Replay day</DropdownMenuLabel>
          {days.map((d) => (
            <DropdownMenuRadioItem key={d.value} value={d.value} closeOnClick aria-label={`${d.longLabel}${d.fixture ? ", fixture data" : ""}, ${formatSymbolCount(d.symbols)}`}>
              <span className="flex-1 tabular-nums">{d.label}</span>
              {d.fixture && <span className="rounded bg-warning-bg px-1 text-[10px] text-warning">Fixture</span>}
              <span className="font-mono text-[10px] text-text-faint tabular-nums">{d.symbols.toLocaleString("en-US")}</span>
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        {onScopeChange && scope && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuRadioGroup value={scope} onValueChange={(v) => (v === "chart" || v === "market") && v !== scope && onScopeChange(v)}>
              <DropdownMenuLabel>Replay</DropdownMenuLabel>
              {SCOPE_OPTIONS.map((o) => (
                <DropdownMenuRadioItem key={o.value} value={o.value} closeOnClick aria-label={`${o.label}, ${o.hint}`}>
                  <span className="flex-1">{o.label}</span>
                  <span className="text-[10px] text-text-faint">{o.hint}</span>
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

interface Jump {
  key: string;
  label: string;
  aria: string;
  /** A Tailwind background class: the session it lands in, or none for an alert. */
  dot?: string;
  target: number | null;
  /** An "any ticker" alert jump opens that ticker too. */
  symbol?: string;
}

/** The player's progress: the day as a thin line in its three session colours, the played part in the accent, the alerts above. */
function ProgressLine({ segments, dots, frac }: { segments: readonly ScrubberSegment[]; dots: readonly AlertDot[]; frac: number | null }) {
  const pct = (f: number) => `${(f * 100).toFixed(3)}%`;
  return (
    <span className="relative h-4 min-w-0 flex-1" aria-hidden="true">
      <span className="absolute inset-x-0 top-1/2 flex h-1 -translate-y-1/2 gap-px overflow-hidden rounded-full">
        {segments.map((s) => (
          <span key={s.kind} className={SESSION_LINE[s.kind]} style={{ flex: `${s.to - s.from} 0 0` }} />
        ))}
      </span>
      {frac !== null && <span className="absolute top-1/2 left-0 h-1 -translate-y-1/2 rounded-l-full bg-primary" style={{ width: pct(frac) }} />}
      {dots.map((d) => (
        <span key={`${d.alert.symbol}-${d.alert.kind}-${d.alert.t}`} className="absolute top-0 size-1 -translate-x-1/2 rounded-full" style={{ left: pct(d.frac), background: REPLAY_ALERT_COLOR[d.alert.kind] }} />
      ))}
      {frac !== null && <span className="absolute top-1/2 h-3 w-[3px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-foreground" style={{ left: pct(frac) }} />}
    </span>
  );
}

/**
 * The replay's controls in the page header (owner, 2026-12-27: the two-tier bar under the charts
 * "takes too much real estate"; mock-up approved the same day). One spot shows one of two things:
 *
 * - stopped: a quiet button, "Practice · Wed Dec 9", that opens the dialog;
 * - running (playing or paused): the player, which is play/pause (the accent), stop, the day, the
 *   clock and the day's progress. Pressing the clock or the line opens the same dialog.
 *
 * The dialog holds everything the bar had: the day (with "This stock / Whole market"), the ticker
 * (opens the search), the full scrubber, the jumps (04:00, the 09:30 open, the previous and next
 * alert), the speeds and play/pause, or Start while stopped. Every change applies at once, so the
 * charts behind it already show where Start will begin.
 *
 * Alert jumps follow the shown ticker's alerts that day; when it has none they cover every ticker
 * ("· any") and a jump opens that ticker (chart-core alertJumpScope). The phone app keeps its own
 * compact bar (chart-native ReplayBar) on the same maths.
 */
export function ReplayPlayer(props: ReplayPlayerProps) {
  const { clock, stopped, open, onOpenChange, wide, className } = props;
  const span = useMemo(() => scrubberSpan(props.bands), [props.bands]);
  const segments = useMemo(() => scrubberSegments(props.bands), [props.bands]);
  const dots = useMemo(() => (span ? alertDots(alertsForSymbol(props.alerts ?? [], props.symbol), span) : []), [props.alerts, props.symbol, span]);
  const controllable = !!clock && clock.mode !== "live";
  const playing = props.play ? props.play.playing : !!clock?.playing;
  const time = clock ? formatEtTime(clock.now, true) : "--:--:--";
  const loading = clock?.loading?.day ?? (props.pendingDay && props.pendingDay !== props.day ? props.pendingDay : null);
  const long = props.days?.find((d) => d.value === props.day)?.label ?? (props.day ? formatDayKey(props.day) : null);
  const short = props.day ? formatDayKey(props.day) : null;
  const playButton = (big: boolean) => (
    <Button
      size="icon"
      className={cn("shrink-0", big ? "size-12 rounded-xl pointer-coarse:size-12 [&_svg]:size-5" : wide ? "size-10 rounded-full" : "size-7 rounded-full pointer-coarse:size-9 [&_svg]:size-3.5")}
      disabled={!controllable}
      aria-label={playing ? "Pause replay" : "Play replay"}
      aria-busy={props.play?.pending || undefined}
      onClick={() => props.onPlayPause(!playing)}
    >
      <Icon name={playing ? "pause" : "play"} />
    </Button>
  );
  return (
    <div className={cn("flex min-w-0 items-center", wide && "w-full", className)}>
      {stopped ? (
        <button
          type="button"
          aria-haspopup="dialog"
          aria-label={`Practice${long ? `, ${long}` : ""}: replay, not live. Set up practice`}
          onClick={() => onOpenChange(true)}
          className={cn(
            "relative inline-flex shrink-0 animate-panel-in cursor-pointer items-center gap-2 rounded-full bg-card font-semibold whitespace-nowrap text-muted-foreground outline-none transition-colors hover:bg-bg-row hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring motion-reduce:animate-none [&_svg]:shrink-0",
            wide ? "h-11 px-4 text-sm [&_svg]:size-4" : "h-8 px-3 text-xs pointer-coarse:h-10 [&_svg]:size-3.5",
            TOUCH_HIT,
          )}
        >
          <Icon name="replay" />
          {loading ? <span className="motion-safe:animate-pulse">Practice · loading {formatDayKey(loading)}…</span> : <span>Practice{short && <> · {wide ? long : <><span className="min-[1280px]:hidden">{short}</span><span className="hidden min-[1280px]:inline">{long}</span></>}</>}</span>}
        </button>
      ) : (
        <div role="group" aria-label="Practice replay, not live" className={cn("flex min-w-0 animate-panel-in items-center rounded-full bg-card motion-reduce:animate-none", wide ? "h-12 w-full gap-1 p-1" : "h-8 gap-1 p-0.5 pointer-coarse:h-11 min-[1100px]:w-[330px] min-[1440px]:w-[430px]")}>
          {playButton(false)}
          <Button variant="ghost" size="icon" className={cn("shrink-0 rounded-full text-muted-foreground", wide ? "size-10" : "size-7 pointer-coarse:size-9 [&_svg]:size-3.5")} disabled={!controllable} aria-label="Stop practice" onClick={props.onStop}>
            <Icon name="stop" />
          </Button>
          <button
            type="button"
            aria-haspopup="dialog"
            aria-label={`Replay controls: ${long ?? "no day"}, ${time} Eastern`}
            onClick={() => onOpenChange(true)}
            className={cn("relative flex h-full min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-full pr-3 pl-1 text-xs whitespace-nowrap outline-none transition-colors hover:bg-bg-row focus-visible:ring-2 focus-visible:ring-ring", TOUCH_HIT)}
          >
            {loading ? (
              <span className="text-muted-foreground motion-safe:animate-pulse">Loading {formatDayKey(loading)}…</span>
            ) : (
              <span className="font-semibold text-muted-foreground">
                <span className={cn("hidden", wide ? "" : "min-[1440px]:inline")}>Practice · </span>
                {short}
              </span>
            )}
            <span className="font-mono text-[13px] font-semibold tabular-nums">{time}</span>
            <span className={cn("min-w-0 flex-1 items-center", wide ? "flex" : "hidden min-[1100px]:flex")}>
              <ProgressLine segments={segments} dots={dots} frac={span && clock ? scrubberFraction(span, clock.now) : null} />
            </span>
          </button>
        </div>
      )}
      <Dialog open={open} onOpenChange={onOpenChange}>
        <DialogContent className="max-w-[760px]">
          <ScrollArea className="min-h-0 flex-1">
            <ReplayControls {...props} span={span} segments={segments} dots={dots} controllable={controllable} loading={loading} playButton={playButton(true)} />
          </ScrollArea>
        </DialogContent>
      </Dialog>
    </div>
  );
}

interface ControlsProps extends ReplayPlayerProps {
  span: ReturnType<typeof scrubberSpan>;
  segments: readonly ScrubberSegment[];
  dots: readonly AlertDot[];
  controllable: boolean;
  loading: string | null;
  playButton: ReactNode;
}

/** What the dialog holds. Exported for the tests: a dialog's portal does not render to a string. */
export function ReplayControls(props: ControlsProps) {
  const { clock, span, segments, dots, controllable, loading, stopped, candles, bands, symbol, price, narrow, onSeek, onSpeedChange, onOpenTicker } = props;
  const alerts = useMemo(() => props.alerts ?? [], [props.alerts]);
  const layout = narrow ? "cover" : "fold";
  const bars = useMemo(() => (span ? scrubberBars(candles, span, SCRUBBER_BARS[layout]) : []), [candles, span, layout]);
  const ticks = useMemo(() => (span ? scrubberTicks(span, SCRUBBER_TICK_HOURS[layout]) : []), [span, layout]);
  const scope = useMemo(() => alertJumpScope(alerts, symbol), [alerts, symbol]);
  const now = clock?.now ?? null;
  const time = clock ? formatEtTime(clock.now, true) : "--:--:--";
  const progress = clock && bands.length ? sessionProgress(clock.now, bands).text : "";
  const prev = now === null ? null : prevAlert(scope.alerts, now);
  const next = now === null ? null : nextAlert(scope.alerts, now);
  const any = scope.any ? " · any" : "";
  const jumps: Jump[] = [
    { key: "start", label: "04:00", aria: "Jump to 04:00, the pre-market open", dot: SESSION_LINE.pre, target: span?.start ?? null },
    { key: "open", label: "09:30 open", aria: "Jump to 09:30, the regular open", dot: SESSION_LINE.regular, target: bands.find((b) => b.kind === "regular")?.start ?? null },
    { key: "prev", label: `Previous alert${any}`, aria: prev ? `Previous alert: ${alertLabel(prev, true)}` : "No earlier alert", target: prev?.t ?? null, ...(scope.any && prev ? { symbol: prev.symbol } : {}) },
    { key: "next", label: `Next alert${any}`, aria: next ? `Next alert: ${alertLabel(next, true)}` : "No later alert", target: next?.t ?? null, ...(scope.any && next ? { symbol: next.symbol } : {}) },
  ];
  const jump = (j: Jump) => {
    if (j.target === null) return;
    if (j.symbol) onOpenTicker?.(j.symbol);
    onSeek(j.target);
  };
  const speed = clock?.speed ?? 1;
  const start = () => {
    props.onPlayPause(true);
    props.onOpenChange(false);
  };
  return (
    <div className={cn("flex flex-col gap-5", narrow ? "p-4" : "p-5")}>
      <div className="flex items-center gap-1">
        <DialogTitle className="not-sr-only m-0 flex-1 text-lg font-semibold">{stopped ? "Set up practice" : "Replay"}</DialogTitle>
        {props.about}
        <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="text-muted-foreground" />}>
          <Icon name="clear" />
        </DialogClose>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        {!stopped && props.playButton}
        <div className="flex min-w-[9.5rem] flex-1 flex-col gap-1.5" role="group" aria-label={clock ? `${time} Eastern, ${progress}` : "Clock not started"}>
          <span className="font-mono text-3xl leading-none font-medium tabular-nums" aria-live="off">
            {time}
          </span>
          <span className="truncate text-[13px] leading-none text-muted-foreground">{progress}</span>
        </div>
        <div className={cn("flex gap-2", narrow && "w-full")}>
          <DayButton day={props.day} days={props.days} onDayChange={props.onDayChange} onOpenChange={props.onDayMenuOpenChange} onScopeChange={props.onScopeChange} pendingDay={props.pendingDay} clock={clock} className={cn("h-11 rounded-xl", narrow && "min-w-0 flex-1")} />
          <Button variant="secondary" className={cn("h-11 gap-2 rounded-xl px-3 text-[13px] font-normal pointer-coarse:h-11", narrow && "min-w-0 flex-1 justify-start")} aria-label={`${symbol || "No ticker"}${price ? `, ${price}` : ""}: search tickers`} onClick={props.onTickerClick}>
            <Icon name="search" />
            <span className="font-semibold">{symbol || "—"}</span>
            {price && <span className="truncate text-muted-foreground tabular-nums">${price}</span>}
          </Button>
        </div>
      </div>
      {span ? (
        <ReplayScrubber span={span} segments={segments} bars={bars} ticks={ticks} dots={dots} now={now} onSeek={onSeek} disabled={!controllable} labels={narrow ? "short" : "long"} className="h-32" />
      ) : (
        <div className="grid h-32 place-items-center rounded-lg bg-bg-row text-xs text-text-faint">{clock ? "No session for this day" : "Waiting for the replay clock…"}</div>
      )}
      <div className="flex flex-wrap items-end gap-x-6 gap-y-4">
        <div className="flex min-w-0 flex-1 basis-[340px] flex-col gap-2">
          <span className="text-xs text-text-faint">Jump to</span>
          <div className={narrow ? "grid grid-cols-2 gap-2" : "flex flex-wrap gap-2"}>
            {jumps.map((j) => (
              <Button key={j.key} variant="secondary" disabled={!controllable || j.target === null} aria-label={j.aria} onClick={() => jump(j)} className="h-10 gap-2 rounded-xl px-3 text-[13px] font-normal pointer-coarse:h-11">
                <span className={cn("size-1.5 shrink-0 rounded-full", j.dot)} style={j.dot ? undefined : { background: REPLAY_ALERT_COLOR.fast }} aria-hidden="true" />
                {j.label}
              </Button>
            ))}
          </div>
        </div>
        <div className={cn("flex flex-col gap-2", narrow && "w-full")}>
          <span className="text-xs text-text-faint">Speed</span>
          <ToggleGroup aria-label="Replay speed" variant="segmented" size="sm" spacing={0.5} value={[String(speed)]} onValueChange={(v) => v[0] && onSpeedChange(Number(v[0]))} disabled={!controllable} className="w-full rounded-xl p-[3px] data-[variant=segmented]:bg-secondary data-[variant=segmented]:p-[3px]">
            {REPLAY_SPEEDS.map((s) => (
              <ToggleGroupItem key={s} value={String(s)} aria-label={`Speed ${replaySpeedLabel(s)}`} className="h-[34px] min-w-11 flex-1 rounded-[9px] text-[13px] font-semibold tabular-nums pointer-coarse:h-[38px]">
                {replaySpeedLabel(s)}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>
        </div>
      </div>
      {stopped && (
        // A day still loading has nothing to play yet: the server says when it is there.
        <Button className="h-12 w-full gap-2 rounded-xl text-base font-semibold pointer-coarse:h-12" disabled={!controllable || !!loading} onClick={start}>
          <Icon name="play" />
          {loading ? `Loading ${formatDayKey(loading)}…` : `Start at ${clock ? formatEtTime(clock.now) : "--:--"}`}
        </Button>
      )}
    </div>
  );
}

const STOPPED_KEY = "sw-replay-stopped";

/**
 * Whether this browser shows practice as stopped. It is the page's own (the replay is one shared
 * clock, but which controls a screen shows is not), remembered across reloads. The clock wins: a
 * replay playing, whoever started it, always shows the player, so nothing ever runs behind a
 * "stopped" button.
 */
export function useReplayStopped(playing: boolean): [boolean, (stopped: boolean) => void] {
  const [stopped, setStopped] = useState(() => {
    try {
      return typeof localStorage === "undefined" || localStorage.getItem(STOPPED_KEY) !== "0";
    } catch {
      return true;
    }
  });
  const set = useCallback((v: boolean) => {
    setStopped(v);
    try {
      localStorage.setItem(STOPPED_KEY, v ? "1" : "0");
    } catch {
      // Storage blocked: it still works, it just is not remembered.
    }
  }, []);
  if (playing && stopped) set(false);
  return [stopped && !playing, set];
}
