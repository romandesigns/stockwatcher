import { describe, expect, test } from "bun:test";
import { glyphAria, type GlyphSpec } from "./glyphs.ts";
import { LULD_PAUSE_MS, type PressureCard } from "./pressure.ts";
import { alertLastPrice } from "./protocol.ts";
import {
  activityDeliveredGlyph,
  alertRowGlyphs,
  detectionStageGlyphKind,
  favoriteRowGlyphs,
  haltRowGlyphs,
  moverRowGlyphs,
  rocketOutcomeReached,
  rocketRowGlyphs,
  rossRowGlyphs,
  shelfNoteGlyph,
  signalRowGlyphs,
  type AlertRuleLike,
} from "./rowGlyphs.ts";

// The per-panel mappings (owner, 2026-12-06, "visual, not numeric"): each glyph's value is the
// exact number it replaces, absent data draws nothing, and the values list keeps every number.

/** A time ring's filled fraction (0 when only the track is drawn). */
const ringFrac = (g: GlyphSpec | null): number => {
  const arc = g?.parts.find((p) => p.k === "circle" && p.dash);
  return arc && arc.k === "circle" && arc.dash ? arc.dash[0] / arc.dash[1] : 0;
};

const MIN = 60_000;

describe("movers", () => {
  const row = { s: "ABCD", price: 2_500_000, chg: 42.3, dv: 12_400_000, halted: false } as never;
  test("Δ bar, $-traded pills and the price in the values; halted only when halted", () => {
    const g = moverRowGlyphs(row, null);
    expect(g.change.kind).toBe("change");
    expect(g.change.value).toBe("+42.3%");
    expect(g.change.label).toBe("Day change today, vs previous close");
    expect(g.dollarVolume.kind).toBe("dollarVolume");
    expect(g.halted).toBeNull();
    expect(g.values[0]).toEqual({ glyph: null, value: "2.50", label: "Price" });
    expect(g.values.map((l) => l.glyph?.kind ?? null)).toEqual([null, "change", "dollarVolume"]);
    const h = moverRowGlyphs({ ...(row as object), halted: true, pcb: "split" } as never, null, "in pre-market");
    expect(h.halted?.kind).toBe("halted");
    expect(h.change.label).toBe("Day change in pre-market, vs previous close, split-adjusted");
  });
});

describe("Runners", () => {
  const flag = (outcome: object, extra: object = {}) => ({ id: "x", s: "ROCK", at: 0, p: 1, last: 1.4, pc: 1, score: 1, reasons: [], outcome, ...extra }) as never;
  const view = (label: string, tone = "good") => ({ outcome: { label, tone } }) as never;
  test("the outcome race is for resolved outcomes only (decision 8)", () => {
    expect(rocketOutcomeReached(flag({ state: "pending", gain: null, drawdown: null, partial: false }), view("…"))).toBeNull();
    expect(rocketOutcomeReached(flag({ state: "rocketed", gain: 34, drawdown: -2, partial: false }), view("+34% ✓"))).toBe(34);
    expect(rocketOutcomeReached(flag({ state: "faded", gain: -3, drawdown: -6, partial: false }), view("−3%"))).toBe(0);
    expect(rocketOutcomeReached(flag({ state: "faded", gain: 2, drawdown: -3, partial: false, gain_2h: 43.4 }), view("ran later +43%"))).toBe(43.4);
    expect(rocketOutcomeReached(flag({ state: "rocketed", gain: 34 }), { outcome: null } as never)).toBeNull();
  });
  test("bursts: +30/+20/+10 ends, −5 first, a fade at its max gain, pending nothing", () => {
    const burst = (state: string, mfe: number | null = null) => flag({ state: "pending" }, { kind: "burst", burst: { outcome: { state, c10: false, c20: false, c30: false, stopped: state === "stopped", mfe, mae: null, settled: true } } });
    expect(rocketOutcomeReached(burst("cont30"), view("+30% before −5%"))).toBe(30);
    expect(rocketOutcomeReached(burst("cont20"), view("+20%"))).toBe(20);
    expect(rocketOutcomeReached(burst("cont10"), view("+10%"))).toBe(10);
    expect(rocketOutcomeReached(burst("stopped"), view("−5% first", "loss"))).toBe(-5);
    expect(rocketOutcomeReached(burst("faded", 7.5), view("faded"))).toBe(7.5);
    expect(rocketOutcomeReached(burst("pending"), view("…"))).toBeNull();
  });
  test("a row: Δ from the previous close, the fresh ring, momentum shape, race; no race while pending", () => {
    const v = { fresh: true, halted: false, burst: null, zone: null, momentum: { state: "breaking_out", since: "30s", provisional: true, note: "" }, outcome: { label: "+34% ✓", tone: "good" } } as never;
    const g = rocketRowGlyphs(flag({ state: "rocketed", gain: 34, drawdown: -2, partial: false }), v, null);
    expect(g.change?.value).toBe("+40.0%");
    expect(glyphAria(g.fresh!)).toBe("Flagged under a minute ago: just now");
    expect(g.momentum.kind).toBe("momentum-breaking_out");
    expect(g.momentum.label).toBe("Momentum · 30s · provisional");
    expect(g.race?.value).toBe("+34% ✓");
    expect(g.values.some((l) => l.glyph?.kind === "race")).toBe(true);
    const pending = rocketRowGlyphs(flag({ state: "pending", gain: null, drawdown: null, partial: false }), v, null);
    expect(pending.race).toBeNull();
    expect(momentumUnknown()).toBe("momentum-watching");
  });
  test("the volume shelf: in (its range), held, lost", () => {
    expect(shelfNoteGlyph({ state: "in_shelf", label: "In volume shelf $1.30–$1.38", baseRate: "about 1 in 3 hold" } as never)).toMatchObject({ kind: "shelf-in", value: "$1.30–$1.38", label: "Volume shelf: price is in it · about 1 in 3 hold" });
    expect(shelfNoteGlyph({ state: "held", label: "" } as never)?.kind).toBe("shelf-held");
    expect(shelfNoteGlyph({ state: "lost", label: "" } as never)?.value).toBe("Lost");
    expect(shelfNoteGlyph(null)).toBeNull();
  });
});

function momentumUnknown(): string {
  const v = { fresh: false, halted: false, burst: null, zone: null, momentum: { state: "garbage", since: "", provisional: false, note: "" }, outcome: null } as never;
  return rocketRowGlyphs({ id: "y", s: "Y", at: 0, p: 1, last: null, pc: null, score: 1, reasons: [], outcome: { state: "pending" } } as never, v, null).momentum.kind;
}

describe("Halt watcher", () => {
  const card: PressureCard = { symbol: "HALT", price: 3.2, changePct: 18.4, risk: 72.4, side: "bull", rise: 12, riseSecs: 30, band: 3.36, toBand: 4.9, pressure: 81, buyShare: 0.78, pace: 3.2 };
  const t = (ms: number) => `T${ms}`;
  const p = (x: number) => x.toFixed(2);
  test("live: the risk number is off the ring but first in the values; rise and band glyphs", () => {
    const g = haltRowGlyphs(card, 0, t, p);
    expect(g.values[0]).toEqual({ glyph: null, value: "72 of 100", label: "Limit-up halt risk" });
    expect(g.rise?.kind).toBe("rise");
    expect(g.rise?.value).toBe("+12 in 30s");
    expect(g.band).not.toBeNull();
    expect(g.halted).toBeNull();
    expect(g.pause).toBeNull();
    expect(g.values.find((l) => l.value === "78% on upticks")).toBeDefined();
  });
  test("a LULD pause drains its ring over 5 minutes; another halt has no ring", () => {
    const start = 1_000_000;
    const halted = { ...card, halt: { start, reason: "LUDP" } } as PressureCard;
    const g = haltRowGlyphs(halted, start + 2 * MIN, t, p);
    expect(g.halted?.value).toBe(`Halted T${start}`);
    expect(g.halted?.label).toBe("LULD pause");
    expect(ringFrac(g.pause)).toBeCloseTo(0.6, 2);
    expect(g.pause?.value).toBe(`reopens ~T${start + LULD_PAUSE_MS}`);
    expect(g.rise).toBeNull();
    expect(g.values[0]!.label).toBe("Limit-up halt risk (frozen at the halt)");
    expect(haltRowGlyphs(halted, null, t, p).pause).toBeNull();
    const news = haltRowGlyphs({ ...card, halt: { start, reason: "T1" } } as PressureCard, start, t, p);
    expect(news.pause).toBeNull();
    expect(news.halted?.label).toBe("Trading halt (T1)");
  });
  test("an extended pause keeps an empty ring and no time; one the close will reopen has none", () => {
    const start = 1_000_000;
    const of = (halt: object, now: number | null = start + 6 * MIN) => haltRowGlyphs({ ...card, halt: { start, reason: "LUDP", ...halt } } as PressureCard, now, t, p);
    const ext = of({ extended: true });
    expect(ringFrac(ext.pause)).toBe(0);
    expect(ext.pause?.value).toBe("extended");
    expect(of({ extended: false }).pause).toBeNull();
    expect(ringFrac(of({ extended: false, reopenEst: start + 5 * MIN }, start + MIN).pause)).toBeCloseTo(0.8, 2);
    expect(of({ extended: false, reopenEst: start + 5 * MIN, reason: "M" }, start).halted?.label).toBe("LULD pause");
  });
  test("the order line stays on the row: band price and time to it, the band alone when halted", () => {
    const eta = { ...card, toBandSecs: 120 } as PressureCard;
    expect(haltRowGlyphs(eta, 0, t, p).bandText).toEqual({ long: "Upper band 3.36 · ~2 min at this pace", short: "↑ 3.36 · ~2 min" });
    expect(haltRowGlyphs({ ...eta, side: "bear", band: 2.9 } as PressureCard, 0, t, p).bandText.short).toBe("↓ 2.90 · ~2 min");
    const halted = haltRowGlyphs({ ...eta, halt: { start: 0, reason: "LUDP" } } as PressureCard, 0, t, p);
    expect(halted.bandText).toEqual({ long: "Upper band 3.36", short: "↑ 3.36" });
    expect(halted.values.at(-1)).toEqual({ glyph: null, value: "Upper band 3.36", label: "As of the halt" });
  });
});

describe("Ross Panel", () => {
  const NS = 1_000_000_000;
  const wire = (admitted: number) => ({ s: "ROSS", gain_bp: 3848, membership: { episodes: [{ admitted_at: admitted }] } }) as never;
  test("NEW drains over its 5 minutes; HALTED is the halted glyph", () => {
    const cutoff = 1_000 * NS;
    const g = rossRowGlyphs(wire(cutoff - 60 * NS), { badge: { label: "NEW" }, price: "3.12" } as never, null, cutoff);
    expect(g.change?.value).toBe("+38.5%");
    expect(ringFrac(g.isNew)).toBeCloseTo(0.8, 2);
    expect(g.isNew?.value).toBe("joined 1m ago");
    expect(g.halted).toBeNull();
    expect(g.values[0]).toEqual({ glyph: null, value: "3.12", label: "Price" });
    const h = rossRowGlyphs(wire(0), { badge: { label: "HALTED" }, price: "—" } as never, null, cutoff);
    expect(h.isNew).toBeNull();
    expect(h.halted?.kind).toBe("halted");
    expect(h.values.some((l) => l.label === "Price")).toBe(false);
  });
});

describe("Signals", () => {
  test("stages map to their icons", () => {
    expect(detectionStageGlyphKind("crossing")).toBe("crossing");
    expect(detectionStageGlyphKind("failed")).toBe("invalidated");
    expect(detectionStageGlyphKind("other")).toBe("armed");
  });
  test("a row: Δ, Ross dot, family, toned stage, age ring from the last material change", () => {
    const now = 10 * 60 * 1e9;
    const group = { selected: { gain_bp: -820, family: "micro_pullback" }, lastMaterialAt: now - 2 * 60 * 1e9 } as never;
    const v = { ross: true, stage: "crossing", label: "Broke trigger", note: "3.15 · 10:38", tone: "accent", pulse: true, news: true, meter: 0.5, price: "3.12" } as never;
    const g = signalRowGlyphs(group, v, now);
    expect(g.change?.value).toBe("−8.2%");
    expect(g.ross?.kind).toBe("ross");
    expect(g.stage).toMatchObject({ kind: "stage-crossing", value: "Broke trigger", ink: "accent", pulse: true });
    expect(g.age.value).toBe("2m ago");
    expect(g.news).toBe(true);
    expect(g.values.find((l) => l.label.startsWith("Price between"))?.value).toBe("50% of the way");
  });
});

describe("Favorites", () => {
  test("Δ against the previous close; stale is the slashed ring; nothing without a wire", () => {
    const g = favoriteRowGlyphs({ s: "FAV", price: 2.2, pc: 2 } as never, { halted: false, stale: "12m", volume: "1.2M", fromHigh: "−3%", pmHigh: "PM high 2.40", empty: false, price: "2.20" } as never, null);
    expect(g.change?.value).toBe("+10.0%");
    expect(g.stale?.kind).toBe("stale");
    expect(g.stale?.value).toBe("12m");
    expect(g.values.find((l) => l.label === "Premarket high")?.value).toBe("2.40");
    expect(favoriteRowGlyphs(null, null, null)).toEqual({ change: null, halted: null, stale: null, values: [] });
  });
});

describe("Alerts", () => {
  const rule = (extra: Partial<AlertRuleLike> = {}): AlertRuleLike => ({ rule: { kind: "price", dir: "above", price: 2.5 }, fire: "once", sessions: ["pre", "regular"], expiresAt: null, editedAt: 0, createdAt: 0, ...extra });
  test("cross direction, the level as text, repeat, three sessions; proximity only with a live price", () => {
    const g = alertRowGlyphs(rule(), 0, null);
    expect(g.cross?.kind).toBe("cross-above");
    expect(g.level).toBe("2.50");
    expect(g.proximity).toBeNull();
    expect(g.repeat.kind).toBe("repeat-once");
    expect(g.sessions.w).toBe(3 * 9 - 1);
    expect(g.expiry).toBeNull();
    expect(alertRowGlyphs(rule(), 0, null, 2.4).proximity).not.toBeNull();
  });
  test("the proximity meter's price comes from alerts.status `last`, and only a good one", () => {
    const status = { phoneToday: 0, phoneBudget: 20, devices: 0, dropped: 0, last: { XLAB: { price: 2.4, ts: 1 }, BAD: { price: Number.NaN, ts: 1 }, ZERO: { price: 0, ts: 1 } } };
    expect(alertLastPrice(status, "XLAB")).toBe(2.4);
    expect(alertLastPrice(status, "BAD")).toBeNull();
    expect(alertLastPrice(status, "ZERO")).toBeNull();
    expect(alertLastPrice(status, "NONE")).toBeNull();
    expect(alertLastPrice({ phoneToday: 0, phoneBudget: 20, devices: 0, dropped: 0 }, "XLAB")).toBeNull();
    expect(alertLastPrice(null, "XLAB")).toBeNull();
    const g = alertRowGlyphs(rule(), 0, null, alertLastPrice(status, "XLAB"));
    expect(g.proximity?.value).toBe("2.40 → 2.50");
    expect(g.values.map((l) => l.label)).toContain(g.proximity!.label);
  });
  test("overnight adds a fourth session; the expiry ring drains from the last edit", () => {
    const g = alertRowGlyphs(rule({ sessions: ["overnight"], expiresAt: 100 * MIN, editedAt: 20 * MIN, createdAt: 0, fire: "every" }), 60 * MIN, "expires Fri");
    expect(g.sessions.w).toBe(4 * 9 - 1);
    expect(g.repeat.kind).toBe("repeat-every");
    expect(g.expiry?.value).toBe("expires Fri");
    expect(ringFrac(g.expiry)).toBeCloseTo(0.5, 2);
  });
  test("a non-price rule has no cross glyph or level", () => {
    const g = alertRowGlyphs(rule({ rule: { kind: "volume" } }), 0, null);
    expect(g.cross).toBeNull();
    expect(g.level).toBeNull();
  });
  test("activity: delivered ✓ or held !, the note as the value", () => {
    expect(activityDeliveredGlyph({ kind: "fired", phone: "sent", note: "" } as never)).toMatchObject({ kind: "delivered", value: "Sent to phone" });
    expect(activityDeliveredGlyph({ kind: "fired", phone: "failed", note: "" } as never)).toMatchObject({ kind: "held", value: "Held" });
    expect(activityDeliveredGlyph({ kind: "held", note: "quiet hours" } as never).value).toBe("quiet hours");
  });
});
