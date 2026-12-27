import { describe, expect, test } from "bun:test";
import { alertDots, alertsForSymbol, etToUtc, scrubberSegments, scrubberSpan, sessionBands, type Clock, type ReplayAlert } from "@stockwatcher/chart-core";
import { renderToStaticMarkup } from "react-dom/server";
import { Dialog } from "./ui/dialog.tsx";
import { ReplayControls, ReplayPlayer, type ReplayPlayerProps } from "./ReplayPlayer.tsx";

// The replay's controls in the page header (owner, 2026-12-27). The maths is tested in chart-core
// replayBar.test.ts; these check what the markup exposes: the one spot that is a button while
// stopped and the player while running, and everything the dialog holds.

const bands = sessionBands({ year: 2026, month: 10, day: 23 });
const at = (h: number, m = 0, s = 0) => etToUtc(2026, 10, 23, h, m, s);
const clock: Clock = { mode: "replay", now: at(11, 11, 35), playing: false, speed: 5 };
const alerts: ReplayAlert[] = [
  { t: at(9, 41, 15), kind: "fast", symbol: "LABT", price: 0.8877 },
  { t: at(13, 0), kind: "run", symbol: "LABT", price: 1.1 },
  { t: at(10, 0), kind: "r2", symbol: "XXII" },
];

const base: ReplayPlayerProps = { clock, onPlayPause: () => {}, onSpeedChange: () => {}, onSeek: () => {}, bands, candles: [{ t: at(9, 31), v: 1000 }], symbol: "LABT", price: "0.9100", onTickerClick: () => {}, alerts, day: "2026-10-23", stopped: false, onStop: () => {}, open: false, onOpenChange: () => {} };

/** The header's spot. */
const header = (p: Partial<ReplayPlayerProps> = {}) => renderToStaticMarkup(<ReplayPlayer {...base} {...p} />);

/** The dialog's contents, as ReplayPlayer passes them (a portal does not render to a string). */
function render(p: Partial<ReplayPlayerProps> = {}) {
  const all = { ...base, ...p };
  const span = scrubberSpan(all.bands);
  return renderToStaticMarkup(
    <Dialog open>
      <ReplayControls {...all} span={span} segments={scrubberSegments(all.bands)} dots={span ? alertDots(alertsForSymbol(all.alerts ?? [], all.symbol), span) : []} controllable={!!all.clock && all.clock.mode !== "live"} loading={all.pendingDay ?? null} playButton={<button type="button">play</button>} />
    </Dialog>,
  );
}

const count = (html: string, s: string) => html.split(s).length - 1;

describe("the header's spot", () => {
  test("stopped: only the button that opens the dialog, and it says this is practice", () => {
    const html = header({ stopped: true });
    expect(count(html, "<button")).toBe(1);
    expect(html).toContain('aria-haspopup="dialog"');
    expect(html).toContain("Practice");
    expect(html).toContain("replay, not live. Set up practice");
    expect(html).not.toContain("11:11:35");
  });

  test("running: play or pause, stop, the day, the clock and the progress; never mistaken for live", () => {
    const html = header();
    expect(html).toContain('aria-label="Practice replay, not live"');
    expect(html).toContain('aria-label="Play replay"');
    expect(html).toContain("bg-primary");
    expect(html).toContain('aria-label="Stop practice"');
    expect(html).toContain("11:11:35");
    expect(html).toContain("Oct 23");
    expect(html).toContain("bg-session-pre-line");
    expect(header({ clock: { ...clock, playing: true } })).toContain('aria-label="Pause replay"');
  });

  test("play: a press the server has not confirmed shows at once, marked busy (chart-core shownPlay)", () => {
    const pending = header({ play: { playing: true, pending: true } });
    expect(pending).toContain('aria-label="Pause replay"');
    expect(pending).toContain('aria-busy="true"');
    const confirmed = header({ clock: { ...clock, playing: true }, play: { playing: true, pending: false } });
    expect(confirmed).toContain('aria-label="Pause replay"');
    expect(confirmed).not.toContain("aria-busy");
  });

  test("a day that is loading says so, stopped or running", () => {
    expect(header({ stopped: true, pendingDay: "2026-10-22" })).toContain("loading Oct 22");
    expect(header({ pendingDay: "2026-10-22" })).toContain("Loading Oct 22");
  });

  test("before the clock there is nothing to control", () => {
    const html = header({ clock: null });
    expect(html).toContain("--:--:--");
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*aria-label="Play replay"|<button[^>]*aria-label="Play replay"[^>]*disabled=""/);
  });
});

describe("the dialog", () => {
  test("stopped it ends in Start at the chosen time; running it has play instead", () => {
    const stopped = render({ stopped: true });
    expect(stopped).toContain("Set up practice");
    expect(stopped).toContain("Start at 11:11");
    expect(stopped).not.toContain(">play<");
    const running = render();
    expect(running).toContain(">Replay<");
    expect(running).toContain(">play<");
    expect(running).not.toContain("Start at");
    // A day still loading has nothing to play yet.
    expect(render({ stopped: true, pendingDay: "2026-10-22" })).not.toContain("Start at");
  });

  test("the clock with its session and time in, the ticker, the three sessions in their colours", () => {
    const html = render();
    expect(html).toContain("11:11:35");
    expect(html).toContain("Regular · 1h 41m in");
    expect(html).toContain('aria-label="LABT, 0.9100: search tickers"');
    for (const k of ["pre", "regular", "after"]) expect(html).toMatch(new RegExp(`bg-session-${k}[ "]`));
    expect(html).toContain(">Pre-market<");
  });

  test("speed: five segments 1× 2× 5× 10× 30×, the current one pressed", () => {
    const html = render();
    expect(html).toContain('aria-label="Replay speed"');
    for (const s of ["1×", "2×", "5×", "10×", "30×"]) expect(html).toContain(`aria-label="Speed ${s}"`);
    expect(html).toMatch(/aria-pressed="true"[^>]*aria-label="Speed 5×"|aria-label="Speed 5×"[^>]*aria-pressed="true"/);
    expect(count(html, 'aria-pressed="true"')).toBe(1);
  });

  test("alert dots: the shown ticker's, each a named button; jumps to the previous and next one", () => {
    const html = render();
    expect(html).toContain('aria-label="Fast move at 09:41:15, $0.8877, jump there"');
    expect(html).toContain('aria-label="Run +20% at 13:00:00, $1.10, jump there"');
    expect(html).not.toContain("R2 flag at 10:00:00");
    expect(html).toContain('aria-label="Previous alert: LABT Fast move at 09:41:15, $0.8877"');
    expect(html).toContain('aria-label="Next alert: LABT Run +20% at 13:00:00, $1.10"');
    // After the last one: Next is disabled and says so.
    const late = render({ clock: { ...clock, now: at(15) } });
    expect(late).toMatch(/<button[^>]*disabled=""[^>]*aria-label="No later alert"|<button[^>]*aria-label="No later alert"[^>]*disabled=""/);
  });

  test("a ticker without alerts that day jumps across every ticker", () => {
    const html = render({ symbol: "QUIET" });
    expect(html).toContain("Next alert · any");
    expect(html).toContain('aria-label="Next alert: LABT Run +20% at 13:00:00, $1.10"');
    expect(html).toContain('aria-label="Previous alert: XXII R2 flag at 10:00:00"');
    expect(html).not.toContain("jump there");
    // No alerts at all: plain labels, both disabled.
    const none = render({ alerts: [] });
    expect(none).not.toContain("· any");
    expect(none).toContain('aria-label="No earlier alert"');
  });

  test("the scrubber is a keyboard slider over 04:00–20:00", () => {
    const html = render();
    expect(html).toContain('role="slider"');
    expect(html).toContain(`aria-valuemin="${at(4)}"`);
    expect(html).toContain(`aria-valuemax="${at(20)}"`);
    expect(html).toContain(`aria-valuenow="${at(11, 11, 35)}"`);
    expect(html).toContain('aria-valuetext="11:11:35 Eastern, regular session"');
    expect(html).toContain('tabindex="0"');
  });

  test("the day chip says when only the chart's stock is replayed (replay.scope.v1)", () => {
    const days = [{ value: "2026-10-23", label: "Fri Oct 23", longLabel: "Friday, October 23", fixture: false, symbols: 7000 }];
    const quick = render({ clock: { ...clock, scope: "chart" }, days, day: "2026-10-23", onDayChange: () => {}, onScopeChange: () => {} });
    expect(quick).toContain(">1 stock<");
    expect(quick).toContain("this stock only, change");
    const whole = render({ clock: { ...clock, scope: "market" }, days, day: "2026-10-23", onDayChange: () => {}, onScopeChange: () => {} });
    expect(whole).not.toContain(">1 stock<");
    expect(whole).not.toContain("this stock only");
  });

  test("live or before the clock: nothing to control", () => {
    const live = render({ clock: { ...clock, mode: "live" } });
    expect(live).toContain('aria-disabled="true"');
    const none = render({ clock: null });
    expect(none).toContain("--:--:--");
    expect(none).toContain("Clock not started");
  });

  test("no native controls, no borders", () => {
    for (const html of [render(), render({ narrow: true }), header(), header({ stopped: true })]) {
      expect(html).not.toMatch(/<(select|input|option|progress|meter)[\s>]/);
      expect(html).not.toMatch(/\bborder(-[a-z])?\b(?!-)/);
    }
  });
});
