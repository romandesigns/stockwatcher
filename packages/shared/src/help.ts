// The Help page (owner, 2026-12-07: "list every single one of these features and explain them, so
// I can always go back whenever I need to learn about the different UI items and their meanings").
// This module is the ONE registry of every visual item in the UI: its name, a plain meaning, what
// each colour or state says, where it shows and what tapping or hovering it does. The web
// (apps/web src/help) and the phone (apps/mobile src/help) render it, each drawing the item with
// the app's REAL renderer (a glyph spec from glyphs.ts, an icon from chart-core icons.ts, or one of
// the client's own components by sample id), so the help can never drift from the screen.
//
// A test (apps/web src/help/help.test.ts) fails when an icon, a glyph builder, a momentum, family,
// stage or shelf kind, or a chip component has no entry here: new UI must be documented.
//
// Copy is for a trader: short, plain, no developer words. English, like the rest of the app.

import {
  ageRingGlyph,
  changeBarGlyph,
  crossRuleGlyph,
  deliveredGlyph,
  dollarVolumeGlyph,
  familyGlyph,
  FAMILY_KINDS,
  haltedGlyph,
  luldBandGlyph,
  momentumGlyph,
  MOMENTUM_KINDS,
  moveVsTypicalGlyph,
  outcomeRaceGlyph,
  pillarsGlyph,
  pressureRiseGlyph,
  proximityGlyph,
  recordGlyph,
  repeatGlyph,
  rvolGlyph,
  sessionsGlyph,
  shelfGlyph,
  sideTriangleGlyph,
  stageGlyph,
  tapeGlyph,
  tapeHistogramGlyph,
  timeRingGlyph,
  trendGlyph,
  valueLines,
  type GlyphInk,
  type GlyphSpec,
  type StageGlyphKind,
  type TapeWire,
  type ValueLine,
} from "./glyphs.ts";
import { burstsInfoGlyph, rossDotGlyph } from "./rowGlyphs.ts";
import { flameMark, newsMark, pathMark, pillarsFromMissing, rvolMark, stageMark, zoneMark, type PathKind, type RowMarks } from "./rowMarks.ts";
import { ALERT_SWITCH_SECTIONS } from "./runnersNotify.ts";

// ---------------------------------------------------------------------------------------- types

export type HelpSectionId = "rows" | "bars" | "chips" | "tags" | "chart" | "status" | "notifications" | "nav";

export interface HelpSection {
  id: HelpSectionId;
  title: string;
  /** One line under the heading. */
  blurb: string;
  /** chart-core icon for the jump-to index. */
  icon: string;
}

/** In page order. */
export const HELP_SECTIONS: readonly HelpSection[] = [
  { id: "rows", title: "Alert rows and their marks", blurb: "The small marks on every panel row: what they flag at a glance.", icon: "menu" },
  { id: "bars", title: "Sparklines and bars", blurb: "Little charts that replace numbers. The exact value is always one hover or hold away.", icon: "sortPercent" },
  { id: "chips", title: "Badges and chips", blurb: "Small labels that arrive on an alert a moment after it fires.", icon: "check" },
  { id: "tags", title: "Halts, LULD and Runners", blurb: "Halt warnings, the LULD bands and how a Runners stock is moving.", icon: "gauge" },
  { id: "chart", title: "Chart controls and timeframes", blurb: "Everything on and around the chart: bar size, chart type, drawing and replay.", icon: "chart" },
  { id: "status", title: "Status and connection", blurb: "Where the data comes from, how fresh it is and which account trades.", icon: "live" },
  { id: "notifications", title: "Notification types", blurb: "Every alert the app can send, by its icon. Turn each on or off in Settings → Alerts.", icon: "bell" },
  { id: "nav", title: "Navigation and settings icons", blurb: "The menu, buttons and settings you move around the app with.", icon: "settings" },
];

/** How a state reads: its status colour, or none. */
export type HelpTone = "good" | "warning" | "danger" | "accent" | "neutral";

/** Client components drawn as a live sample (each client maps the id to its own component). */
export type HelpSampleId = "confidenceChip" | "spreadChip" | "noQuoteChip" | "spikeChip" | "alertCountChip" | "haltGauge" | "sparkline" | "flame" | "values" | "navBadge" | "accountBadge";

export type HelpVisual =
  /** A shared glyph spec, drawn by the client's Glyph renderer. */
  | { t: "glyph"; g: GlyphSpec }
  /** A chart-core icon in a palette role; `chip` sets it on a tinted round chip (the source chips). */
  | { t: "icon"; name: string; ink?: GlyphInk; chip?: boolean }
  /** A row's marks line, drawn by the client's MarksLine. */
  | { t: "marks"; marks: RowMarks }
  /** One of the client's own components, with a sample argument; `fallback` where a client lacks it. */
  | { t: "sample"; id: HelpSampleId; arg?: string; fallback: HelpVisual }
  /** Plain text in the row's mono style (a timeframe, a price). */
  | { t: "text"; text: string };

export interface HelpState {
  name: string;
  meaning: string;
  tone?: HelpTone;
  visual?: HelpVisual;
}

export interface HelpItem {
  id: string;
  section: HelpSectionId;
  name: string;
  /** One or two plain sentences. */
  meaning: string;
  visual: HelpVisual;
  states?: readonly HelpState[];
  /** Where it appears. */
  where: string;
  /** What tapping, holding or hovering it does. */
  action: string;
  /** Source names this entry documents beyond its visuals (`glyph:changeBarGlyph`, `chip:SpreadChip`). */
  documents?: readonly string[];
}

// ---------------------------------------------------------------------------------------- helpers

const glyph = (g: GlyphSpec): HelpVisual => ({ t: "glyph", g });
const icon = (name: string, ink?: GlyphInk, chip?: boolean): HelpVisual => ({ t: "icon", name, ...(ink ? { ink } : {}), ...(chip ? { chip } : {}) });
const sample = (id: HelpSampleId, fallback: HelpVisual, arg?: string): HelpVisual => ({ t: "sample", id, fallback, ...(arg !== undefined ? { arg } : {}) });
const NO_MARKS: RowMarks = { flame: null, pillars: null, rvol: null, news: null, path: null, zone: null, stage: null, tail: null };
const marks = (m: Partial<RowMarks>): HelpVisual => ({ t: "marks", marks: { ...NO_MARKS, ...m } });

/** A fixed clock for the samples, so they look the same on every visit. */
const NOW = Date.UTC(2026, 11, 7, 15, 0);
const clock = (ms: number) => {
  const d = new Date(ms - 5 * 3600_000);
  const h = d.getUTCHours();
  return `${((h + 11) % 12) + 1}:${String(d.getUTCMinutes()).padStart(2, "0")} ${h < 12 ? "AM" : "PM"}`;
};

const HOVER_TIP = "Hover it (or hold it on a phone) to see its exact value.";
const PANELS = "Top Gainers, Hot stocks, Runners, Ross, Signals and Favorites rows";

const stageVisual = (k: StageGlyphKind, ink: GlyphInk): HelpVisual => glyph({ ...stageGlyph(k, "", ""), ink });

const pathStage = (k: PathKind, mins: number) => pathMark(k, NOW - mins * 60_000, NOW, clock);

// ---------------------------------------------------------------------------------------- rows
const FAMILY_MEANING: Record<string, string> = {
  momentum_building: "Higher steps: momentum building.",
  upward_acceleration: "The climb is getting steeper.",
  ignition: "A sudden burst off a quiet base.",
  expansion: "The range is widening upward.",
  micro_pullback: "A small dip in a strong move, then up again.",
  range_breakout: "Price leaves a tight range upward.",
};
const MOMENTUM_MEANING: Record<string, string> = {
  breaking_out: "Pushing through a level now (pulses).",
  running: "Moving up steadily.",
  building: "Pressure is building before a move.",
  pullback: "Dipping back after a move.",
  watching: "Quiet; being watched.",
  fading: "Losing steam, drifting down.",
  halted: "Trading is paused.",
};


// ---------------------------------------------------------------------------------------- tape and trend

/** Help samples of the tape glyph (glyphs.ts `tapeGlyph`). */
const TAPE_SAMPLE = (strength: TapeWire["strength"], atAsk: number, speed: number): TapeWire => ({ strength, leans: strength === "strong" ? 3 : strength === "mixed" ? 2 : 1, at_ask: atAsk, at_bid: Math.max(0, 0.8 - atAsk), book: 1.4, rate: 4, rate_x: speed === 3 ? 3.4 : speed === 2 ? 2 : 1.1, speed, trades: 120, buckets: [], window_s: 30 });

const HISTOGRAM_SAMPLE: [number, number][] = [
  [0.2, 0.1],
  [0.35, 0.05],
  [0.3, 0.2],
  [0.6, 0.1],
  [1, 0.15],
  [0.8, 0.3],
];

/** What the tape mark is, and what the history showed (measured 2026-12-08; see TAPE_EVIDENCE). */
// Both texts state what the 2021-25 measurement showed (Layer 2 report, 2026-12-08) and no more:
// strong tape reached +10 % before -5 % more often, the result per trade did not change.
const TAPE_MEANING = "How the trading looked in the 30 seconds before the alert. The solid part of the pill is the share of shares bought at the ask; the chevrons are how fast it traded against the minute before. Bid and ask sizes are top of book only (we have no deeper book). On past alerts, a strong tape reached +10% before −5% a little more often than a weak one (about 21% against 17%), but the average result per trade was the same. A note, never a filter.";
const TREND_MEANING = "The price at the alert against the stock's 200-day average. The dot sits over or under the dashed average; the line tilts with the average's direction. On past alerts, those with the trend moved less: they reached +10% less often and lost a little less per trade. Neither side was profitable on average. A note, never a filter.";

const ROWS: HelpItem[] = [
  {
    id: "row-flame",
    section: "rows",
    name: "Look now (flame)",
    meaning: "A Buying burst fired in the last 5 minutes and the price is still at or above where it fired. The strongest early sign the app has, not a sure trade.",
    visual: sample("flame", icon("flame", "flame")),
    states: [{ name: "Lit", meaning: "Burst under 5 minutes old and price holding. It goes out on its own.", tone: "warning" }],
    where: `Before the ticker on ${PANELS}.`,
    action: "Hover for how long ago the burst fired and its price. Tap the row for the chart.",
    documents: ["component:Flame"],
  },
  {
    id: "row-ticker",
    section: "rows",
    name: "Ticker and price",
    meaning: "The stock's symbol, and its last price, dimmed. The price is the only number left on a row, and the first thing a narrow row drops.",
    visual: { t: "text", text: "ABCD 2.41" },
    where: "Every panel row, the alerts list and the search.",
    action: "Tap: open the chart. Hover the ticker or hold the row: its exact values. In the search, tap then hold a ticker to copy it.",
  },
  {
    id: "row-values",
    section: "rows",
    name: "Exact values card",
    meaning: "Every value a row's marks stand for, as numbers: price first, then each mark with what it is.",
    visual: sample("values", icon("more", "dim")),
    where: "Over any panel row.",
    action: "Desktop: rest the pointer on the ticker, or focus the row with the keyboard. Phone: press and hold the row; the sheet also has Copy ticker and Open chart.",
    documents: ["component:ValueList"],
  },
  {
    id: "row-pillars",
    section: "rows",
    name: "Five pillars",
    meaning: "Five dots for price range, day gain, relative volume, float and news. Filled = passes, ring = missing.",
    visual: marks({ pillars: pillarsFromMissing([{ pillar: "float", state: "FAIL" }]) }),
    states: [
      { name: "Filled dot", meaning: "That pillar passes.", tone: "neutral", visual: glyph(pillarsGlyph([{ state: "pass" }], 1, "")) },
      { name: "Ring", meaning: "That pillar is missing (or not known yet).", tone: "neutral", visual: glyph(pillarsGlyph([{ state: "fail" }], 0, "")) },
    ],
    where: "Ross, Runners and Favorites rows.",
    action: `${HOVER_TIP} The tip names the missing pillars.`,
    documents: ["glyph:pillarsGlyph"],
  },
  {
    id: "row-news",
    section: "rows",
    name: "News today",
    meaning: "The stock has qualifying news today, such as an FDA decision, earnings or an SEC filing.",
    visual: marks({ news: newsMark(true, "regulatory_decision") }),
    states: [
      { name: "Grey", meaning: "News of any kind.", tone: "neutral", visual: icon("news", "dim") },
      { name: "Amber", meaning: "An offering, warrants or other financing: dilution risk.", tone: "warning", visual: icon("news", "warning") },
    ],
    where: "Ross, Runners, Signals, Favorites and Pending rows.",
    action: "Hover for the kind of news and its source.",
  },
  {
    id: "row-zone",
    section: "rows",
    name: "Demand zone",
    meaning: "The price is inside an automatic demand zone, a band where buyers stepped in before. Zones held about 6 in 10 retests.",
    visual: marks({ zone: zoneMark({ lo: 2.3, hi: 2.38, tested: false }) }),
    states: [
      { name: "Solid", meaning: "First time back in the zone.", tone: "neutral" },
      { name: "Faded", meaning: "The price has been back in it before (retested).", tone: "neutral" },
    ],
    where: "Runners rows.",
    action: "Hover for the zone's price range.",
  },
  {
    id: "row-stage",
    section: "rows",
    name: "Setup stage and meter",
    meaning: "Where a pullback setup stands. The bar beside it shows how far the price has come from the stop (left) to the trigger (right end).",
    visual: marks({ stage: stageMark("near", 2_550_000, 2_300_000, 820) }),
    states: [
      { name: "Forming", meaning: "A setup is taking shape; no trigger yet.", tone: "neutral", visual: stageVisual("forming", "faint") },
      { name: "Armed", meaning: "Trigger and stop are set.", tone: "neutral", visual: stageVisual("armed", "dim") },
      { name: "At the trigger", meaning: "Price is just under the trigger.", tone: "warning", visual: stageVisual("near", "warning") },
      { name: "Crossing", meaning: "Price is crossing the trigger now (the close is still pending).", tone: "accent", visual: stageVisual("crossing", "accent") },
      { name: "Broke the trigger", meaning: "The candle closed above the trigger.", tone: "neutral", visual: stageVisual("triggered", "text") },
      { name: "Failed", meaning: "The setup broke down.", tone: "neutral", visual: stageVisual("invalidated", "faint") },
    ],
    where: "Ross, Runners, Signals and Favorites rows, on the right.",
    action: "Hover for the stage with its trigger and stop prices.",
    documents: ["glyph:stageGlyph", "glyph:stageMarkGlyph"],
  },
  {
    id: "row-family",
    section: "rows",
    name: "Signal family",
    meaning: "Which kind of price pattern a Signals detector found, drawn as that shape.",
    visual: glyph(familyGlyph("micro_pullback")),
    states: FAMILY_KINDS.map((k) => {
      const g = familyGlyph(k);
      return { name: g.value, meaning: FAMILY_MEANING[k] ?? "A detector family.", visual: glyph(g) };
    }),
    where: "Signals rows, and the detection link on Ross rows.",
    action: HOVER_TIP,
    documents: ["glyph:familyGlyph"],
  },
  {
    id: "row-ross-dot",
    section: "rows",
    name: "On the Ross Panel",
    meaning: "This stock is also on the Ross Panel, the five-pillar watchlist.",
    visual: glyph(rossDotGlyph()),
    where: "Signals rows.",
    action: HOVER_TIP,
    documents: ["glyph:rossDotGlyph"],
  },
  {
    id: "row-side",
    section: "rows",
    name: "Bull and Bear heads",
    meaning: "Hot stocks splits into the strongest gainers (Bull) and the biggest losers (Bear). The triangles point the list's way.",
    visual: glyph(sideTriangleGlyph("bull")),
    states: [
      { name: "Bull", meaning: "Up the most today.", tone: "good", visual: glyph(sideTriangleGlyph("bull")) },
      { name: "Bear", meaning: "Down the most today.", tone: "danger", visual: glyph(sideTriangleGlyph("bear")) },
    ],
    where: "Hot stocks section headings.",
    action: "None; the heading names the list.",
    documents: ["glyph:sideTriangleGlyph"],
  },
  {
    id: "row-info",
    section: "rows",
    name: "Info (ⓘ)",
    meaning: "A short research note about a list, such as what a Buying burst usually does next.",
    visual: glyph(burstsInfoGlyph()),
    where: "Runners section headings (Bursts).",
    action: "Hover or tap for the note.",
    documents: ["glyph:infoGlyph", "glyph:burstsInfoGlyph"],
  },
  {
    id: "row-ring",
    section: "rows",
    name: "Time ring",
    meaning: "A ring that empties as time passes: the filled arc is the time left in a window (an hour since a flag, 5 minutes of NEW, a LULD pause, an alert's expiry).",
    visual: glyph(ageRingGlyph(12 * 60_000, "Flagged")),
    states: [
      { name: "Fresh", meaning: "Under a minute old: full ring with a pulsing dot.", tone: "accent", visual: glyph(timeRingGlyph(1, "just now", "", { fresh: true })) },
      { name: "Draining", meaning: "The less ring, the older (or the less time left).", tone: "neutral", visual: glyph(timeRingGlyph(0.45, "", "")) },
      { name: "NEW on Ross", meaning: "Joined the Ross Panel in the last 5 minutes.", tone: "neutral", visual: glyph(timeRingGlyph(0.7, "", "")) },
      { name: "LULD pause", meaning: "Time left before a LULD pause should reopen (it can be extended).", tone: "warning", visual: glyph(timeRingGlyph(0.6, "", "", { tone: "warning" })) },
      { name: "Stale", meaning: "Empty and slashed: the price has not traded lately.", tone: "neutral", visual: glyph(timeRingGlyph(0, "", "", { stale: true })) },
    ],
    where: "Runners paths, Ross NEW, Signals age, Halt watcher pauses, Favorites and alert expiry.",
    action: HOVER_TIP,
    documents: ["glyph:timeRingGlyph", "glyph:ageRingGlyph"],
  },
];


// ---------------------------------------------------------------------------------------- bars

const BARS: HelpItem[] = [
  {
    id: "bar-sparkline",
    section: "bars",
    name: "Day sparkline",
    meaning: "The day's price as a small line. Dotted lines mark the previous close and, when there is one, the setup's trigger. The thick tail is the last minute.",
    visual: sample("sparkline", icon("chartArea", "good")),
    states: [
      { name: "Green line", meaning: "Price is above where the day started.", tone: "good" },
      { name: "Red line", meaning: "Price is below where the day started.", tone: "danger" },
      { name: "Tail colour", meaning: "Green, red or grey: the last minute went up, down or flat.", tone: "neutral" },
    ],
    where: "Ross, Runners and Favorites rows.",
    action: "Hover for the last minute's move.",
    documents: ["component:RowLine"],
  },
  {
    id: "bar-change",
    section: "bars",
    name: "Day change bar",
    meaning: "How much the stock is up or down today against the previous close. Right of the centre tick = up, left = down. Longer = bigger (a log scale, so +5% and +300% both read).",
    visual: glyph(changeBarGlyph(42)),
    states: [
      { name: "Up", meaning: "Grows right, green.", tone: "good", visual: glyph(changeBarGlyph(18)) },
      { name: "Down", meaning: "Grows left, red.", tone: "danger", visual: glyph(changeBarGlyph(-12)) },
      { name: "Flat", meaning: "Just the centre tick.", tone: "neutral", visual: glyph(changeBarGlyph(0)) },
      { name: "Past +300%", meaning: "Full bar with a caret: more than the bar can show.", tone: "good", visual: glyph(changeBarGlyph(420)) },
    ],
    where: "Every panel row with a price.",
    action: HOVER_TIP,
    documents: ["glyph:changeBarGlyph"],
  },
  {
    id: "bar-dollar-volume",
    section: "bars",
    name: "Dollar volume pills",
    meaning: "How much money has traded today. Four pills fill from the bottom at $250K, $1M, $10M and $50M.",
    visual: glyph(dollarVolumeGlyph(12e6)),
    states: [
      { name: "No pills", meaning: "Under $250K: thin.", tone: "neutral", visual: glyph(dollarVolumeGlyph(100e3)) },
      { name: "1 pill", meaning: "$250K to $1M.", tone: "neutral", visual: glyph(dollarVolumeGlyph(500e3)) },
      { name: "2 pills", meaning: "$1M to $10M.", tone: "neutral", visual: glyph(dollarVolumeGlyph(4e6)) },
      { name: "3 pills", meaning: "$10M to $50M.", tone: "neutral", visual: glyph(dollarVolumeGlyph(20e6)) },
      { name: "4 pills", meaning: "$50M or more.", tone: "neutral", visual: glyph(dollarVolumeGlyph(80e6)) },
    ],
    where: "Top Gainers and Hot stocks rows.",
    action: HOVER_TIP,
    documents: ["glyph:dollarVolumeGlyph"],
  },
  {
    id: "bar-rvol",
    section: "bars",
    name: "Relative volume",
    meaning: "Today's volume against the stock's usual. More bars = busier than normal.",
    visual: marks({ rvol: rvolMark(6.2) }),
    states: [
      { name: "1 bar", meaning: "Under 2× usual.", tone: "neutral", visual: glyph(rvolGlyph(1, "")) },
      { name: "2 bars", meaning: "2× to 5×.", tone: "neutral", visual: glyph(rvolGlyph(2, "")) },
      { name: "3 bars", meaning: "Above 5×.", tone: "neutral", visual: glyph(rvolGlyph(3, "")) },
    ],
    where: "Ross, Runners and Favorites rows.",
    action: HOVER_TIP,
    documents: ["glyph:rvolGlyph"],
  },
  {
    id: "bar-burst-progress",
    section: "bars",
    name: "Burst progress",
    meaning: "How far a Buying burst has moved since its alert, against a typical burst (+18% at the end tick).",
    visual: glyph(moveVsTypicalGlyph(9)),
    where: "Runners rows in the Bursts section.",
    action: HOVER_TIP,
    documents: ["glyph:moveVsTypicalGlyph"],
  },
  {
    id: "bar-race",
    section: "bars",
    name: "Outcome race",
    meaning: "How a finished Runners alert turned out. The tick is the alert price; left runs to −5% (the stop), right to +30% with ticks at +10% and +20%. The dot is where it got to.",
    visual: glyph(outcomeRaceGlyph(20, "good", "+20% before −5%")),
    states: [
      { name: "Green", meaning: "Reached its target before −5%.", tone: "good", visual: glyph(outcomeRaceGlyph(30, "good", "")) },
      { name: "Red", meaning: "Hit −5% first.", tone: "danger", visual: glyph(outcomeRaceGlyph(-5, "loss", "")) },
      { name: "Grey", meaning: "Faded, or moved later than the window.", tone: "neutral", visual: glyph(outcomeRaceGlyph(6, "muted", "")) },
    ],
    where: "Runners rows, once the outcome is known (never while pending).",
    action: HOVER_TIP,
    documents: ["glyph:outcomeRaceGlyph"],
  },
  {
    id: "bar-record",
    section: "bars",
    name: "Runners record",
    meaning: "Today's Runners flags as dots. Filled green dots are the ones that rocketed.",
    visual: glyph(recordGlyph(3, 8)!),
    where: "The Runners panel heading.",
    action: "Hover for the count and the strategy behind it.",
    documents: ["glyph:recordGlyph", "glyph:rocketRecordGlyph"],
  },
  {
    id: "bar-tape",
    section: "bars",
    name: "Tape",
    meaning: TAPE_MEANING,
    visual: glyph(tapeGlyph(TAPE_SAMPLE("strong", 0.68, 3))),
    states: [
      { name: "Strong", meaning: "Bright: all three lean buy (more bought at the ask than sold at the bid, more size on the bid than the ask, trading faster than the minute before).", tone: "neutral", visual: glyph(tapeGlyph(TAPE_SAMPLE("strong", 0.68, 3))) },
      { name: "Mixed", meaning: "Dim: two of the three lean buy.", tone: "neutral", visual: glyph(tapeGlyph(TAPE_SAMPLE("mixed", 0.45, 2))) },
      { name: "Weak", meaning: "Faint: one or none lean buy; sellers lead.", tone: "neutral", visual: glyph(tapeGlyph(TAPE_SAMPLE("weak", 0.18, 1))) },
      { name: "1–3 chevrons", meaning: "Speed against the minute before: under 1.5×, under 3×, 3× or faster.", tone: "neutral" },
      { name: "No mark", meaning: "No quote or no trade in those 30 seconds. Never guessed.", tone: "neutral" },
    ],
    where: "Runners rows, a moment after the alert (after the spread).",
    action: `${HOVER_TIP} The values show the % at the ask and at the bid, the bid and ask sizes and the trades per second.`,
    documents: ["glyph:tapeGlyph"],
  },
  {
    id: "bar-trend",
    section: "bars",
    name: "Trend (200-day average)",
    meaning: TREND_MEANING,
    visual: glyph(trendGlyph({ ma200: 2.1, vs_ma: 0.38, slope: 0.004, side: "with" })),
    states: [
      { name: "With trend", meaning: "Dot over a rising line: above a rising 200-day average.", tone: "neutral", visual: glyph(trendGlyph({ ma200: 2.1, vs_ma: 0.38, slope: 0.004, side: "with" })) },
      { name: "Against trend", meaning: "Dot under a falling line: below a falling 200-day average.", tone: "neutral", visual: glyph(trendGlyph({ ma200: 6.4, vs_ma: -0.62, slope: -0.01, side: "against" })) },
      { name: "Mixed", meaning: "Above a falling average, or below a rising one.", tone: "neutral", visual: glyph(trendGlyph({ ma200: 1.8, vs_ma: 0.2, slope: -0.003, side: "mixed" })) },
      { name: "No mark", meaning: "Fewer than 200 trading days of history.", tone: "neutral" },
    ],
    where: "Runners rows, beside the tape.",
    action: `${HOVER_TIP} The values show the average's price and its slope over 5 days.`,
    documents: ["glyph:trendGlyph"],
  },
  {
    id: "bar-proximity",
    section: "bars",
    name: "Alert proximity meter",
    meaning: "How close the price is to a price alert's level. The dot travels right toward the level mark as the price gets closer (within 15%).",
    visual: glyph(proximityGlyph(2.31, 2.5, "above")),
    where: "Alerts page and phone Alerts tab, on live price alerts.",
    action: "Hover for the price, the level and the distance.",
    documents: ["glyph:proximityGlyph"],
  },
  {
    id: "bar-sessions",
    section: "bars",
    name: "Sessions watched",
    meaning: "Which parts of the day an alert watches: one pill each for pre-market, regular hours and after hours (and overnight when on). Filled = watched.",
    visual: glyph(sessionsGlyph([true, true, false])),
    where: "Alerts page and phone Alerts tab.",
    action: HOVER_TIP,
    documents: ["glyph:sessionsGlyph"],
  },
];

// ---------------------------------------------------------------------------------------- chips

const CHIPS: HelpItem[] = [
  {
    id: "chip-confidence",
    section: "chips",
    name: "High confidence",
    meaning: "The research model's top tier for this alert, scored 30 seconds after it fired. In testing about 3 in 10 reached +10% before −5%, against 2 in 10 of the rest. Not a buy signal.",
    visual: sample("confidenceChip", icon("insights", "text")),
    where: "Runners rows and the notification log.",
    action: "Hover for the full sentence. Narrow rows show just “High”.",
    documents: ["component:ConfidenceChip"],
  },
  {
    id: "chip-spread",
    section: "chips",
    name: "Spread",
    meaning: "What the alert cost to trade when it fired: the gap between bid and ask, as a %.",
    visual: sample("spreadChip", { t: "text", text: "Spread 0.42%" }, "42"),
    states: [
      { name: "Grey", meaning: "1% or less: a normal cost.", tone: "neutral", visual: sample("spreadChip", { t: "text", text: "0.42%" }, "42") },
      { name: "Amber", meaning: "Over 1% up to 3%: costly to trade.", tone: "warning", visual: sample("spreadChip", { t: "text", text: "1.6%" }, "160") },
      { name: "Red", meaning: "Over 3%: very costly to trade.", tone: "danger", visual: sample("spreadChip", { t: "text", text: "4.2%" }, "420") },
    ],
    where: "Runners rows and the notification log, a moment after the alert.",
    action: "Hover for the cost in words. Narrow rows drop the word “Spread”.",
    documents: ["component:SpreadChip"],
  },
  {
    id: "chip-no-quote",
    section: "chips",
    name: "No live quote",
    meaning: "There was no usable bid or ask when the alert fired, so its cost to trade is unknown. These alerts worked about half as often.",
    visual: sample("noQuoteChip", icon("quoteOff", "warning")),
    where: "Runners rows and the notification log, in place of the spread.",
    action: "Hover for the sentence. Narrow rows say “No quote”.",
    documents: ["component:NoQuoteChip"],
  },
  {
    id: "chip-spike",
    section: "chips",
    name: "Spiking",
    meaning: "The alert fired far above where the stock traded a minute earlier, so it is likely near the top of a spike. Wait for a pullback.",
    visual: sample("spikeChip", icon("spike", "warning")),
    where: "Runners rows and the notification log.",
    action: "Hover for the sentence. Narrow rows say “Spiking”.",
    documents: ["component:SpikeChip"],
  },
  {
    id: "chip-alert-count",
    section: "chips",
    name: "Alert count",
    meaning: "How many alerts this stock had today and the time of the latest, folded into one row instead of one notification each.",
    visual: sample("alertCountChip", { t: "text", text: "12 alerts · 10:37" }),
    where: "Runners rows, when a stock alerted more than once.",
    action: "Hover for the latest alert's text. Narrow rows show “12×”.",
    documents: ["component:AlertCountChip"],
  },
  {
    id: "chip-nav-badge",
    section: "chips",
    name: "Unseen alerts badge",
    meaning: "The number of your alerts that fired since you last opened the Alerts page.",
    visual: sample("navBadge", { t: "text", text: "3" }, "3"),
    where: "On the Alerts item of the main menu.",
    action: "Open Alerts to clear it.",
    documents: ["component:Badge"],
  },
  {
    id: "chip-star",
    section: "chips",
    name: "Favorite star",
    meaning: "Adds a ticker to your Favorites panel, on every device.",
    visual: icon("starOn", "accent"),
    states: [
      { name: "Outline", meaning: "Not a favorite.", tone: "neutral", visual: icon("star", "dim") },
      { name: "Filled", meaning: "In your Favorites.", tone: "accent", visual: icon("starOn", "accent") },
    ],
    where: "Each chart's header, panel rows (Top Gainers, Hot stocks, Runners, Ross, Favorites) and the ticker search.",
    action: "Tap to add or remove.",
  },
];

// ---------------------------------------------------------------------------------------- tags

const PATH_MEANING: Record<PathKind, [string, string]> = {
  runner: ["R2 flag", "The main Runners path flagged it: the stock is starting to run with real money behind it."],
  burst: ["Buying burst", "Heavy buying was confirmed on the tape, usually 5–9 minutes into a move."],
  fast: ["Fast move", "+8% in a minute or +12% in 15 seconds on real trades."],
  run: ["Run +20%", "A +20% leg within 15 minutes. Recorded only since Nov 22, not sent."],
  running: ["Running", "The stock started running by its own range, with its move and money."],
};
const PATH_ICON: Record<PathKind, string> = { runner: "pathRunner", burst: "pathBurst", fast: "pathFast", run: "pathRun", running: "pathRunning" };

const TAGS: HelpItem[] = [
  {
    id: "tag-halted",
    section: "tags",
    name: "Halted",
    meaning: "Trading in this stock is paused by the exchange.",
    visual: glyph(haltedGlyph("Halted", "Trading paused")),
    where: "Any row whose stock is halted, and the Halt watcher.",
    action: "Hover for when it halted and why (a LULD pause or another halt).",
    documents: ["glyph:haltedGlyph"],
  },
  {
    id: "tag-halt-gauge",
    section: "tags",
    name: "Halt risk gauge",
    meaning: "A half ring that fills with the risk of a LULD halt, 0 to 100. The dot marks the reading. A possible halt, not a forecast.",
    visual: sample("haltGauge", icon("gauge", "good"), "bull"),
    states: [
      { name: "Green", meaning: "Buying is pushing toward the upper band (limit-up).", tone: "good", visual: sample("haltGauge", icon("gauge", "good"), "bull") },
      { name: "Red", meaning: "Selling is pushing toward the lower band (limit-down).", tone: "danger", visual: sample("haltGauge", icon("gauge", "critical"), "bear") },
      { name: "Grey", meaning: "Halted (frozen at the halt) or the reading is old.", tone: "neutral", visual: sample("haltGauge", icon("gauge", "faint"), "halted") },
    ],
    where: "Halt watcher rows.",
    action: "Hover the row or hold it for the exact risk, pressure and band.",
    documents: ["component:PressureGauge"],
  },
  {
    id: "tag-luld-band",
    section: "tags",
    name: "LULD band wall",
    meaning: "How close the price is to its LULD band, the price where trading would pause. The bar is the band, the dot is the price closing in.",
    visual: glyph(luldBandGlyph(1.2, "bull", "")),
    states: [
      { name: "Wall on top, green", meaning: "Heading for the upper band (limit-up).", tone: "good", visual: glyph(luldBandGlyph(2, "bull", "")) },
      { name: "Wall at the bottom, red", meaning: "Heading for the lower band (limit-down).", tone: "danger", visual: glyph(luldBandGlyph(2, "bear", "")) },
      { name: "Touching, pulsing", meaning: "At the band now.", tone: "warning", visual: glyph(luldBandGlyph(0, "bull", "")) },
    ],
    where: "Halt watcher rows, with the band price and time to it at this pace beside it.",
    action: "Hover for the % to go. The band price is the price to place an order at ahead of the halt.",
    documents: ["glyph:luldBandGlyph"],
  },
  {
    id: "tag-pressure-rise",
    section: "tags",
    name: "Pressure rise",
    meaning: "How fast the buying or selling pressure is building. More lit chevrons = faster; they point the way the pressure pushes.",
    visual: glyph(pressureRiseGlyph(40, 30, "bull")),
    states: [
      { name: "1 chevron", meaning: "Building slowly.", tone: "good", visual: glyph(pressureRiseGlyph(5, 30, "bull")) },
      { name: "2 chevrons", meaning: "Building.", tone: "good", visual: glyph(pressureRiseGlyph(25, 30, "bull")) },
      { name: "3 chevrons", meaning: "Building fast.", tone: "good", visual: glyph(pressureRiseGlyph(60, 30, "bull")) },
      { name: "Pointing down, red", meaning: "Selling pressure toward limit-down.", tone: "danger", visual: glyph(pressureRiseGlyph(25, 30, "bear")) },
    ],
    where: "Halt watcher rows.",
    action: HOVER_TIP,
    documents: ["glyph:pressureRiseGlyph"],
  },
  ...(Object.keys(PATH_MEANING) as PathKind[]).map(
    (k): HelpItem => ({
      id: `tag-path-${k}`,
      section: "tags",
      name: `Runners path: ${PATH_MEANING[k][0]}`,
      meaning: `${PATH_MEANING[k][1]} The ring beside it empties over the hour since.`,
      visual: marks({ path: pathStage(k, 9) }),
      where: `Runners, Ross and Favorites rows; the same icon marks its notifications.`,
      action: "Hover for the path, the time it fired and how long ago.",
      documents: [`icon:${PATH_ICON[k]}`],
    }),
  ),
  {
    id: "tag-momentum",
    section: "tags",
    name: "Momentum",
    meaning: "How a Runners stock is moving right now, as one shape per state. The shape alone tells them apart; colour is a second cue.",
    visual: glyph(momentumGlyph("breaking_out")),
    states: MOMENTUM_KINDS.map((k) => {
      const g = momentumGlyph(k);
      return { name: g.value, meaning: MOMENTUM_MEANING[k] ?? "A momentum state.", tone: g.ink === "accent" ? "accent" : g.ink === "warning" ? "warning" : "neutral", visual: glyph(g) } satisfies HelpState;
    }),
    where: "Runners rows.",
    action: "Hover for since when, and whether it is still provisional.",
    documents: ["glyph:momentumGlyph"],
  },
  {
    id: "tag-shelf",
    section: "tags",
    name: "Volume shelf",
    meaning: "A price band where a lot of volume traded. About 1 in 3 hold, 1 in 2 fail.",
    visual: glyph(shelfGlyph("in", "", "")),
    states: [
      { name: "In it", meaning: "The price is inside the shelf now.", tone: "neutral", visual: glyph(shelfGlyph("in", "", "")) },
      { name: "Held (✓)", meaning: "The price came back into it and held.", tone: "good", visual: glyph(shelfGlyph("held", "", "")) },
      { name: "Lost (✗)", meaning: "The price fell through it.", tone: "danger", visual: glyph(shelfGlyph("lost", "", "")) },
    ],
    where: "Runners rows.",
    action: HOVER_TIP,
    documents: ["glyph:shelfGlyph", "glyph:shelfNoteGlyph"],
  },
];


// ---------------------------------------------------------------------------------------- chart

const TIMEFRAME_MEANING: [string, string, string][] = [
  ["10s", "10 seconds", "Bars for execution timing."],
  ["15s", "15 seconds", "Bars for execution timing."],
  ["30s", "30 seconds", "Inspect the entry."],
  ["1m", "1 minute", "Momentum and entries."],
  ["5m", "5 minutes", "The bigger structure of the setup."],
  ["1h", "1 hour", "Several days at a glance."],
  ["1d", "1 day", "Daily bars: regular-hours prices, the whole day's volume."],
  ["1w", "1 week", "Weekly bars, Monday to Friday."],
];

const CHART_TYPE_HELP: [string, string, string][] = [
  ["chartCandles", "Candles", "Bodies and wicks, coloured by close vs open."],
  ["chartHollow", "Hollow candles", "Hollow when the close is at or above the open; colour by close vs the previous close."],
  ["chartBars", "Bars", "Open tick on the left, close tick on the right."],
  ["chartHeikinAshi", "Heikin-Ashi", "Averaged candles that smooth the trend. The price label and readout stay real."],
  ["chartLine", "Line", "Closing prices as a line."],
  ["chartArea", "Area", "Closing prices over a soft fill."],
  ["chartBaseline", "Baseline", "Above or below the previous close, in two colours."],
];

const DRAW_HELP: [string, string, string][] = [
  ["cursor", "Cursor", "Pan, inspect candles and select drawings."],
  ["trend", "Trend line", "A line through two points."],
  ["ray", "Ray", "A line from a point that runs on to the edge."],
  ["hline", "Horizontal line", "A price level across the chart. Can carry an alert."],
  ["vline", "Vertical line", "A moment in time, top to bottom."],
  ["rect", "Rectangle", "A shaded price and time range."],
  ["supply", "Supply zone", "A red band where sellers waited, running on to the latest candle."],
  ["demand", "Demand zone", "A green band where buyers waited, running on to the latest candle. The same icon marks a row in a demand zone."],
  ["measure", "Measure", "Price, percent and time between two points."],
  ["long", "Long position", "Entry, target and stop for a buy (key L)."],
  ["short", "Short position", "Entry, target and stop for a sell (key S)."],
  ["trash", "Delete", "Removes the selected drawing (or press Del)."],
  ["undo", "Undo", "Step back one drawing change (Ctrl+Z)."],
  ["redo", "Redo", "Step forward again (Ctrl+Shift+Z)."],
  ["rotate", "Flip layout", "Switches the drawing palette between a column and a row."],
  ["grip", "Move handle", "Drag the drawing palette somewhere else."],
  ["pencil", "Drawing tools", "Shows or hides the drawing palette."],
  ["color", "Colour", "Recolours the selected drawing. In Settings it is Appearance (dark, light or system)."],
];

const CHART: HelpItem[] = [
  {
    id: "chart-tape",
    section: "chart",
    name: "Tape before an alert",
    meaning: "The 30 seconds before a numbered alert, shaded, with a small histogram at the foot of the chart: bars up are volume bought at the ask, bars down volume sold at the bid, in 5-second slices. Grey on purpose: it is context, not a signal.",
    visual: glyph(tapeHistogramGlyph(HISTOGRAM_SAMPLE)),
    where: "The Insights ticker chart, behind each alert marker that has a tape mark.",
    action: "Pick the alert in the history list to see its tape in numbers on its row.",
    documents: ["glyph:tapeHistogramGlyph"],
  },
  {
    id: "chart-ma200",
    section: "chart",
    name: "MA200 tag",
    meaning: "The stock's 200-day average price as a dashed line with an MA200 tag at the right edge. When it is far above or below the chart, the tag sits at the top or bottom edge with an arrow.",
    visual: { t: "text", text: "MA200" },
    where: "The Insights ticker chart, when the day's alerts have a trend mark.",
    action: "None: it is a reference line.",
  },
  {
    id: "chart-timeframes",
    section: "chart",
    name: "Timeframes",
    meaning: "The size of each bar on the chart. The selected one is raised.",
    visual: { t: "text", text: "1m" },
    states: TIMEFRAME_MEANING.map(([tf, name, m]) => ({ name, meaning: m, visual: { t: "text", text: tf } })),
    where: "The chart header (a wheel on phones), on the Dashboard and the Chart page.",
    action: "Tap one to rebuild the chart in that bar size.",
    documents: ["timeframes"],
  },
  ...CHART_TYPE_HELP.map(([name, title, m]): HelpItem => ({ id: `chart-type-${name}`, section: "chart", name: `Chart type: ${title}`, meaning: m, visual: icon(name, "dim"), where: "Settings → Chart → Chart type.", action: "Tap to draw the chart this way. Only the drawing changes; prices stay real." })),
  ...DRAW_HELP.map(([name, title, m]): HelpItem => ({ id: `chart-draw-${name}`, section: "chart", name: title, meaning: m, visual: icon(name, "dim"), where: "The drawing palette on the chart.", action: name === "cursor" || name === "trash" || name === "undo" || name === "redo" || name === "rotate" || name === "grip" || name === "pencil" || name === "color" ? "Tap it." : "Pick it, then click or drag on the chart. The active tool turns accent." })),
  { id: "chart-indicators", section: "chart", name: "Indicators", meaning: "Adds lines such as VWAP and moving averages, and their settings.", visual: icon("indicators", "dim"), where: "The chart header.", action: "Tap to open the list; the gear beside each one edits it." },
  { id: "chart-levels", section: "chart", name: "Levels", meaning: "Shows or hides price levels: volume profile, halts, LULD bands, key levels, opening range, yesterday's high and close, round numbers and fills. All levels shows every one at once.", visual: icon("levels", "dim"), where: "The chart's menus and the Signals panel's filter.", action: "Tap to choose which levels draw." },
  { id: "chart-trades", section: "chart", name: "Trades on the chart", meaning: "Shows your fills and orders on the chart.", visual: icon("trades", "dim"), where: "The chart's layer menu.", action: "Tap to show or hide." },
  { id: "chart-trade", section: "chart", name: "Trade", meaning: "Opens the order ticket. Orders go to the simulator or your Alpaca paper account, never real money.", visual: icon("trade", "accent"), where: "The chart header.", action: "Tap to open the order ticket." },
  { id: "chart-to-latest", section: "chart", name: "Back to latest", meaning: "Scrolls the chart back to the newest candle after you panned away.", visual: icon("toLatest", "dim"), where: "On the chart, after panning.", action: "Tap it." },
  { id: "chart-screen", section: "chart", name: "Charts shown", meaning: "How many charts the panel shows, 1 to 4.", visual: icon("screen", "dim"), where: "The Dashboard and Chart page headers.", action: "Tap to pick 1–4 charts. In the notification log this icon means desktop and web." },
  { id: "chart-link", section: "chart", name: "Link charts", meaning: "When on, the next ticker you pick loads into every chart.", visual: icon("paperclip", "dim"), states: [{ name: "Off", meaning: "A ticker loads into the selected chart only.", tone: "neutral", visual: icon("paperclip", "dim") }, { name: "On", meaning: "Linked: every chart follows.", tone: "accent", visual: icon("paperclip", "accent") }], where: "The Dashboard and Chart page headers.", action: "Tap to toggle." },
  { id: "chart-pop-out", section: "chart", name: "Open in its own window", meaning: "Moves a dashboard chart into a window of its own, to put on another monitor. Its place on the dashboard waits for it.", visual: icon("popOut", "dim"), where: "Each dashboard chart's header.", action: "Tap it, or drag the chart's header out of the window and let go where it should open." },
  { id: "chart-pop-in", section: "chart", name: "Back to the dashboard", meaning: "Returns a chart from its own window to its place on the dashboard, with the ticker and timeframe it has now.", visual: icon("popIn", "dim"), where: "The header of a chart in its own window, and its place on the dashboard (Bring back).", action: "Tap it. Closing the window does the same." },
  { id: "chart-chart", section: "chart", name: "Chart", meaning: "Opens or stands for a chart.", visual: icon("chart", "dim"), where: "Chart settings, the replay controls and chart menus.", action: "Tap to open the chart." },
  { id: "trades-wallet", section: "chart", name: "Buying power", meaning: "The money your practice account starts with.", visual: icon("wallet", "dim"), where: "Trades options, on the Chart page's Trades panel.", action: "Type an amount, then start over with it." },
  { id: "trades-size", section: "chart", name: "Trade size", meaning: "How big each new practice trade starts: a share of your account at risk, or a number of shares.", visual: icon("layers", "dim"), where: "Trades options.", action: "Pick Risk or Shares, then set the amount. You can still change it on each trade." },
  { id: "trades-fee", section: "chart", name: "Fee", meaning: "What each practice trade costs. It is taken off the result.", visual: icon("fee", "dim"), where: "Trades options.", action: "Tap − or + to change it." },
  { id: "trades-confirm", section: "chart", name: "Confirm orders", meaning: "Asks before each practice order is sent.", visual: icon("confirm", "dim"), where: "Trades options.", action: "Switch it off to send orders at once." },
  { id: "trades-export", section: "chart", name: "Export", meaning: "Saves your past practice trades as a spreadsheet.", visual: icon("download", "dim"), where: "Trades options.", action: "Tap to download." },
  { id: "trades-performance", section: "chart", name: "Performance", meaning: "How your past practice trades went: the result, wins and losses, and charts by day, hour and stock.", visual: icon("performance", "dim"), where: "The Chart page's Trades panel, beside its options.", action: "Tap to open. Pick a period, or tap a stock to see only its trades." },
  { id: "trades-average-win", section: "chart", name: "Average win", meaning: "What a winning trade made, on average.", visual: icon("averageWin", "good"), where: "Performance.", action: "Compare it with the average loss: wins should be bigger." },
  { id: "trades-average-loss", section: "chart", name: "Average loss", meaning: "What a losing trade cost, on average.", visual: icon("averageLoss", "critical"), where: "Performance.", action: "If it is bigger than the average win, try a tighter stop." },
  { id: "trades-best", section: "chart", name: "Best trade", meaning: "The trade that made the most.", visual: icon("bestTrade", "good"), where: "Performance.", action: "Look for it in the history below." },
  { id: "trades-worst", section: "chart", name: "Worst trade", meaning: "The trade that lost the most.", visual: icon("worstTrade", "critical"), where: "Performance.", action: "Look for it in the history below." },
  { id: "chart-replay-play", section: "chart", name: "Play and pause replay", meaning: "Runs or stops the replay clock on a recorded day.", visual: icon("play", "accent"), states: [{ name: "Play", meaning: "The day plays on.", tone: "accent", visual: icon("play", "accent") }, { name: "Pause", meaning: "The clock is stopped.", tone: "neutral", visual: icon("pause", "dim") }], where: "The replay controls on the Chart page. Also the Halted / Resumed notification icons.", action: "Tap to play or pause." },
  { id: "chart-replay-stop", section: "chart", name: "Stop practice", meaning: "Pauses the replay and puts its controls away. Your place in the day and your practice account stay.", visual: icon("stop", "dim"), where: "The replay player in the practice page's header.", action: "Tap to stop; the Practice button brings the controls back." },
  { id: "chart-replay-step", section: "chart", name: "Step", meaning: "Moves the replay forward one bar while paused.", visual: icon("step", "dim"), where: "The replay controls.", action: "Tap to step." },
  { id: "chart-replay-alerts", section: "chart", name: "Previous and next alert", meaning: "Jumps the replay to the alert before or after now.", visual: icon("alertNext", "dim"), states: [{ name: "Previous", meaning: "Back to the last alert.", visual: icon("alertPrev", "dim") }, { name: "Next", meaning: "On to the next alert.", visual: icon("alertNext", "dim") }], where: "The replay controls.", action: "Tap to jump." },
  { id: "chart-replay-day", section: "chart", name: "Replay day", meaning: "Picks which recorded day to practise on.", visual: icon("calendar", "dim"), where: "The replay controls, and the day picker in Insights.", action: "Tap to choose a day." },
  ...(
    [
      ["sortDollar", "Sort by dollar volume", "Most money traded first (the default)."],
      ["sortPercent", "Sort by change", "Biggest % move first."],
      ["sortPrice", "Sort by price", "Highest price first."],
      ["sortAlpha", "Sort by ticker", "A to Z."],
    ] as const
  ).map(([name, title, m]): HelpItem => ({ id: `chart-${name}`, section: "chart", name: title, meaning: m, visual: icon(name, "dim"), where: "Top Gainers and Hot stocks headings.", action: "Tap to sort; tap again to reverse." })),
  {
    id: "chart-session",
    section: "chart",
    name: "Trading session (Top Gainers)",
    meaning: "Which part of the trading day Top Gainers ranks. The clock shows the session picked now; a green dot beside it means that session is open right now.",
    visual: icon("session", "dim"),
    states: [
      { name: "Day", meaning: "The whole day, % against the previous close (the default).", tone: "neutral", visual: { t: "text", text: "Day" } },
      { name: "Overnight (Night)", meaning: "20:00–04:00 ET, counted with the day it ends on. % from the session's first trade.", tone: "neutral", visual: { t: "text", text: "Night" } },
      { name: "Pre-market (Pre)", meaning: "04:00–09:30 ET. % from the session's first trade.", tone: "neutral", visual: { t: "text", text: "Pre" } },
      { name: "Regular (Reg)", meaning: "09:30–16:00 ET. % from the session's first trade.", tone: "neutral", visual: { t: "text", text: "Reg" } },
      { name: "After-hours (After)", meaning: "16:00–20:00 ET. % from the session's first trade.", tone: "neutral", visual: { t: "text", text: "After" } },
      { name: "Green dot", meaning: "This session is open right now.", tone: "good" },
      { name: "Check", meaning: "In the list, the session being shown.", tone: "accent", visual: icon("check", "accent") },
    ],
    where: "The Top Gainers heading, beside the sort icons.",
    action: "Tap to open the session list, then tap a session to show it. Tap outside (or Back on the phone) to close.",
  },
];

// ---------------------------------------------------------------------------------------- status

const STATUS: HelpItem[] = [
  { id: "status-live", section: "status", name: "Live market", meaning: "The page shows the live market feed.", visual: icon("live", "good", true), where: "Beside the logo on the Dashboard, and on live alerts.", action: "Hover for where the data comes from." },
  {
    id: "status-replay",
    section: "status",
    name: "Replay / Practice",
    meaning: "A recorded day on the replay clock, with a simulated account. Never live data.",
    visual: icon("replay", "dim", true),
    states: [
      { name: "Grey", meaning: "Replay of real recorded market data.", tone: "neutral", visual: icon("replay", "dim", true) },
      { name: "Amber", meaning: "Test (fixture) data, not market data.", tone: "warning", visual: icon("replay", "warning", true) },
    ],
    where: "The Chart page header (Practice badge) and the main menu's Chart item.",
    action: "Tap the Practice badge for what practice covers.",
  },
  {
    id: "status-account",
    section: "status",
    name: "Account badge",
    meaning: "Which account an order goes to. Never real money.",
    visual: sample("accountBadge", icon("gauge", "warning")),
    states: [
      { name: "Simulator (amber)", meaning: "Simulated fills on our own server: cash only, with the spread charged and big orders filled bit by bit.", tone: "warning", visual: icon("gauge", "warning") },
      { name: "Alpaca paper (green)", meaning: "Your Alpaca paper account (paper money, real market).", tone: "good", visual: icon("trade", "good") },
      { name: "Alpaca paper · offline (amber)", meaning: "The paper account is not connected right now.", tone: "warning", visual: icon("trade", "warning") },
    ],
    where: "The order ticket, the chart header and Settings → Trading.",
    action: "Hover for details. Change it in Settings → Trading.",
    documents: ["component:AccountBadge"],
  },
  {
    id: "status-stale",
    section: "status",
    name: "Stale price",
    meaning: "The price has not traded lately, so it may be old.",
    visual: glyph(timeRingGlyph(0, "", "", { stale: true })),
    where: "Favorites rows, and the Halt watcher's “last known risk”.",
    action: HOVER_TIP,
  },
  {
    id: "status-delivery",
    section: "status",
    name: "Delivered or held",
    meaning: "Whether a notification reached your phone or desk, or was held back (and why).",
    visual: glyph(deliveredGlyph(true, "Sent")),
    states: [
      { name: "Sent (✓)", meaning: "Delivered.", tone: "neutral", visual: glyph(deliveredGlyph(true, "Sent")) },
      { name: "Held (!)", meaning: "Not sent: a limit, quiet hours or a switch held it. The log says why.", tone: "warning", visual: glyph(deliveredGlyph(false, "Held")) },
    ],
    where: "The notification log in Insights and the Alerts activity.",
    action: "Tap the log row for the details.",
    documents: ["glyph:deliveredGlyph", "glyph:activityDeliveredGlyph"],
  },
  { id: "status-phone", section: "status", name: "Phones", meaning: "In the notification log: what happened on your phones.", visual: icon("phone", "dim"), states: [{ name: "Grey", meaning: "Sent to the phone.", visual: icon("phone", "dim") }, { name: "Amber", meaning: "Held for the phone.", tone: "warning", visual: icon("phone", "warning") }], where: "The notification log, beside the desktop icon.", action: "Tap the row for details." },
  { id: "status-insights", section: "status", name: "Research mark", meaning: "Marks research: the Insights page, research detectors and model tags.", visual: icon("insights", "dim"), where: "The main menu's Insights item, the confidence chip and research notifications.", action: "Tap the menu item to open Insights (notification log, scorecard and your own trades)." },
];

// ---------------------------------------------------------------------------------------- notifications

const NOTIFICATIONS: HelpItem[] = [
  ...ALERT_SWITCH_SECTIONS.flatMap((sec) =>
    sec.items.map(
      (it): HelpItem => ({
        id: `notif-${it.key}`,
        section: "notifications",
        name: `${sec.label}: ${it.name}`,
        meaning: it.description,
        visual: icon(it.icon, "dim"),
        where: `Phone, desktop and web notifications; switch in Settings → Alerts → ${sec.label}. Every one is in Insights → Notifications.`,
        action: "Tap the notification to open that ticker's chart.",
      }),
    ),
  ),
  {
    id: "notif-price",
    section: "notifications",
    name: "Price alert",
    meaning: "An alert you set fired: a price crossed your level, or the price touched one of your drawings.",
    visual: icon("bell", "dim"),
    where: "A bell toast on any page, your phone, and the Alerts page's activity.",
    action: "Tap Chart on the toast to open that ticker. A drawing alert's toast has Got it, which stops it ringing on the chart.",
  },
  {
    id: "notif-rule",
    section: "notifications",
    name: "Alert rule: crosses above or below",
    meaning: "A price alert's direction: it fires when the price crosses the level going up, or going down.",
    visual: glyph(crossRuleGlyph("above")),
    states: [
      { name: "Above", meaning: "Fires on a cross upward.", visual: glyph(crossRuleGlyph("above")) },
      { name: "Below", meaning: "Fires on a cross downward.", visual: glyph(crossRuleGlyph("below")) },
    ],
    where: "The Alerts list.",
    action: "Tap the row's ⋯ to edit, pause or delete the alert.",
    documents: ["glyph:crossRuleGlyph"],
  },
  {
    id: "notif-repeat",
    section: "notifications",
    name: "Repeat",
    meaning: "Whether an alert fires once and stops, or every time the price crosses.",
    visual: glyph(repeatGlyph(false)),
    states: [
      { name: "Once", meaning: "Fires one time, then turns off.", visual: glyph(repeatGlyph(true)) },
      { name: "Every time", meaning: "Fires on every cross.", visual: glyph(repeatGlyph(false)) },
    ],
    where: "The Alerts list.",
    action: HOVER_TIP,
    documents: ["glyph:repeatGlyph"],
  },
  { id: "notif-sound", section: "notifications", name: "Alert sound", meaning: "Whether drawing alerts play their tone, on every device, and how loud.", visual: icon("sound", "dim"), states: [{ name: "On", meaning: "Alerts play their tone.", visual: icon("sound", "dim") }, { name: "Off", meaning: "Muted everywhere.", visual: icon("soundOff", "dim") }], where: "The Alerts page header.", action: "Tap for the switch, the volume and a test of each tone. A browser needs one click before it can play sounds." },
  { id: "notif-add", section: "notifications", name: "New alert", meaning: "Creates a price alert.", visual: icon("plus", "dim"), where: "The Alerts page. In Settings → Alerts the same icon marks Follow-ups.", action: "Tap to open the alert form." },
];

// ---------------------------------------------------------------------------------------- nav

const NAV: HelpItem[] = [
  { id: "nav-dashboard", section: "nav", name: "Dashboard", meaning: "The main page: up to 4 live charts and the live panels.", visual: icon("dashboard", "dim"), where: "Main menu.", action: "Tap to open. The active page's icon turns accent." },
  { id: "nav-alerts", section: "nav", name: "Alerts", meaning: "Your price alerts and what fired.", visual: icon("bell", "dim"), where: "Main menu.", action: "Tap to open. The badge counts unseen fires." },
  { id: "nav-opportunities", section: "nav", name: "Opportunities", meaning: "Stocks an alert fired on that are also cheap enough to trade, with the price to wait for. Each one that gets there is traded on paper by the server: +10%, −5% or 30 minutes. The line on top is what that made after costs. It has lost money so far, so it is a list to learn from, not a tip.", visual: icon("trade", "dim"), where: "Dashboard and Practice, first in the right column (web) or among the first cards (phone). Hidden while empty.", action: "Tap a stock for its chart. The button beside it opens a practice trade sized to your account." },
  { id: "nav-trades-panel", section: "nav", name: "Trades panel", meaning: "Your past practice trades, newest first: a trade runs from the first share in to the last share out. The list stays when a seek or a new day empties the practice account.", visual: icon("trades", "dim"), where: "The Practice page's bottom row, once you have closed a trade.", action: "Click a trade to load its stock into the chart. Hide the panel in Settings → Panels." },
  { id: "nav-panels", section: "nav", name: "Panels", meaning: "Which panels the Dashboard and the Practice page may show.", visual: icon("dashboard", "dim"), where: "Settings → Panels (web and desktop).", action: "Switch a panel off and the others take its space; Time & sales gives its space to the charts. Reset layout puts moved panels back." },
  { id: "nav-panel-grip", section: "nav", name: "Move a panel", meaning: "Moves a panel to the right column or the bottom row, or swaps two side by side. Each page keeps its own arrangement, on every computer.", visual: icon("grip", "dim"), where: "The left edge of a panel's heading (web and desktop).", action: "Drag a panel by its heading. In the other area it goes where the line shows; on a panel of its own area the two swap. On touch, hold the heading first. Or press the dots and pick from the list." },
  { id: "nav-settings", section: "nav", name: "Settings", meaning: "Trading account, Runners and alert switches, chart, drawing and appearance.", visual: icon("settings", "dim"), where: "Bottom of the menu (desktop), the page header gear (phone web), the last tab (phone app).", action: "Tap to open Settings." },
  { id: "nav-help", section: "nav", name: "Help", meaning: "This page: every icon and mark in the app, explained.", visual: icon("help", "dim"), where: "The side menu on desktop and tablet; Settings → Help on a phone (web and app).", action: "Tap to open." },
  { id: "nav-rail", section: "nav", name: "Collapse or expand the menu", meaning: "Narrows the side menu to icons, or widens it to show names.", visual: icon("sidebarCollapse", "dim"), states: [{ name: "Collapse", meaning: "Icons only.", visual: icon("sidebarCollapse", "dim") }, { name: "Expand", meaning: "Icons and names.", visual: icon("sidebarExpand", "dim") }], where: "Far left of each page header (desktop and tablet).", action: "Tap to toggle; the choice is kept on this device." },
  { id: "nav-search", section: "nav", name: "Search", meaning: "Finds a ticker with live quotes.", visual: icon("search", "dim"), where: "The Dashboard header and the replay controls.", action: "Tap, type a ticker, pick it to load it in the selected chart." },
  { id: "nav-clear", section: "nav", name: "Close or clear", meaning: "Closes a dialog or clears a search.", visual: icon("clear", "dim"), where: "Dialogs, sheets and search boxes.", action: "Tap it." },
  { id: "nav-chevrons", section: "nav", name: "Arrows (chevrons)", meaning: "Open, close, go back or go on.", visual: icon("chevronDown", "dim"), states: [{ name: "Down / up", meaning: "Expand or collapse a list or panel.", visual: icon("chevronUp", "dim") }, { name: "Right", meaning: "Open the next level.", visual: icon("chevronRight", "dim") }, { name: "Left", meaning: "Back.", visual: icon("chevronLeft", "dim") }], where: "Panel headings, Settings and Insights.", action: "Tap it." },
  { id: "nav-check", section: "nav", name: "Check", meaning: "Selected, or sent.", visual: icon("check", "dim"), where: "Menus, filters and the notification log's Sent filter.", action: "Tap the item to select it." },
  { id: "nav-menu", section: "nav", name: "Menu / filter", meaning: "Opens a list's options or filter. Turns accent when a filter is changed.", visual: icon("menu", "dim"), where: "Panel headings (Highs), the Chart page, and the log's All filter.", action: "Tap to open." },
  { id: "nav-sign-out", section: "nav", name: "Sign out", meaning: "Ends this browser's access to StockWatcher. Other devices stay signed in.", visual: icon("signOut", "dim"), where: "Settings → Sign-in on the web and desktop.", action: "Tap Sign out; your email and a code sign you back in." },
  { id: "nav-more", section: "nav", name: "More", meaning: "More actions for this item.", visual: icon("more", "dim"), where: "Alert rows, Ross rows and the replay controls.", action: "Tap for edit, pause, delete or more controls." },
];

// ---------------------------------------------------------------------------------------- the registry

/** Every item, in section order. */
export const HELP_ITEMS: readonly HelpItem[] = [...ROWS, ...BARS, ...CHIPS, ...TAGS, ...CHART, ...STATUS, ...NOTIFICATIONS, ...NAV];

/** The items of one section, in order. */
export const helpItemsIn = (items: readonly HelpItem[], section: HelpSectionId): HelpItem[] => items.filter((i) => i.section === section);

const norm = (s: string) => s.toLowerCase().normalize("NFKD").replace(/[̀-ͯ]/g, "");

/** The text a search matches against: name, meaning, states, where and action. */
export function helpHaystack(i: HelpItem): string {
  return norm([i.name, i.meaning, i.where, i.action, ...(i.states ?? []).flatMap((s) => [s.name, s.meaning])].join(" \n "));
}

/** Items matching every word of `query` (case and accents ignored); all items for a blank query. */
export function filterHelp(items: readonly HelpItem[], query: string): HelpItem[] {
  const words = norm(query).split(/\s+/).filter(Boolean);
  if (!words.length) return [...items];
  return items.filter((i) => {
    const h = helpHaystack(i);
    return words.every((w) => h.includes(w));
  });
}

/** Every visual an item draws (its own, its states', and a sample's fallback). */
export function helpVisuals(i: HelpItem): HelpVisual[] {
  const out: HelpVisual[] = [];
  const add = (v: HelpVisual | undefined) => {
    if (!v) return;
    out.push(v);
    if (v.t === "sample") add(v.fallback);
  };
  add(i.visual);
  for (const s of i.states ?? []) add(s.visual);
  return out;
}

/**
 * What the registry documents: each item's `documents`, plus `icon:<name>` for every icon drawn,
 * `kind:<glyph kind>` for every glyph drawn, and the icons and kinds a marks line draws.
 */
export function helpCoverage(items: readonly HelpItem[] = HELP_ITEMS): Set<string> {
  const out = new Set<string>();
  for (const i of items) {
    for (const d of i.documents ?? []) out.add(d);
    for (const v of helpVisuals(i)) {
      if (v.t === "icon") out.add(`icon:${v.name}`);
      if (v.t === "glyph") out.add(`kind:${v.g.kind}`);
      if (v.t === "marks") {
        const m = v.marks;
        if (m.flame) out.add("icon:flame");
        if (m.news) out.add("icon:news");
        if (m.zone) out.add("icon:demand");
        if (m.path) out.add(`icon:${PATH_ICON[m.path.kind]}`);
        if (m.stage) out.add(`kind:stage-${m.stage.stage}`);
      }
    }
  }
  return out;
}

/** The values card sample: a Top Gainers row's lines. */
export function helpSampleValues(): ValueLine[] {
  return valueLines("2.41", "Price", [changeBarGlyph(42, "Day change today, vs previous close"), dollarVolumeGlyph(12.4e6), rvolGlyph(3, "Relative volume 6.2×")]);
}

/** The flame sample's mark (lit). */
export const helpSampleFlame = () => flameMark({ at: NOW - 2 * 60_000, p: 2.3, flame: { lit: true } }, 2.41, NOW);

/** The sparkline sample: a day that dipped then ran, the last minute up, a trigger inside. */
export const HELP_SPARK = {
  line: { kind: "day" as const, values: [2.0, 1.96, 1.94, 2.02, 2.1, 2.06, 2.18, 2.26, 2.21, 2.3, 2.34, 2.29, 2.38, 2.41].map((p) => Math.round(p * 1e6)), prevClose: 1.98e6, tone: "good" as const },
  tail: { tone: "good" as const, label: "Last minute +1.3%" },
  trigger: 2.36e6,
};

/** Halt gauge samples by arg. */
export const HELP_GAUGE: Record<string, { value: number; side: "bull" | "bear"; halted: boolean; label: string }> = {
  bull: { value: 68, side: "bull", halted: false, label: "Limit-up halt risk 68 of 100" },
  bear: { value: 52, side: "bear", halted: false, label: "Limit-down halt risk 52 of 100" },
  halted: { value: 74, side: "bull", halted: true, label: "Halted; risk frozen at 74 of 100" },
};
