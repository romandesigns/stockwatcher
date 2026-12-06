import { describe, expect, test } from "bun:test";
import {
  ageRingGlyph,
  agoText,
  alertProximity,
  bandGap,
  burstProgress,
  CHANGE_BAR_ARM,
  changeBarGlyph,
  changeBarLength,
  compactDollars,
  dollarVolumeGlyph,
  dollarVolumeLevel,
  familyGlyph,
  FAMILY_KINDS,
  glyphAria,
  luldBandGlyph,
  momentumGlyph,
  MOMENTUM_KINDS,
  outcomeRaceGlyph,
  pressureRiseGlyph,
  raceX,
  recordGlyph,
  RECORD_MAX_DOTS,
  riseChevrons,
  sessionsGlyph,
  glyphPct,
  timeRingGlyph,
  valueLines,
  type GlyphSpec,
} from "./glyphs.ts";
import { gaugeEnd, GAUGE } from "./pressure.ts";
import { DARK_PALETTE, LIGHT_PALETTE, parseThemePref, resolveTheme } from "./palette.ts";

const fill = (g: GlyphSpec, i: number) => (g.parts[i] as { fill?: string }).fill;

describe("Δ day change bar (log scale, owner decision 5)", () => {
  test("length grows logarithmically and is capped at ±300 %", () => {
    expect(changeBarLength(0)).toBe(1.5);
    expect(changeBarLength(300)).toBe(CHANGE_BAR_ARM);
    expect(changeBarLength(900)).toBe(CHANGE_BAR_ARM);
    // Ranks by eye: +20 % clearly shorter than +180 %, which is shorter than +300 %.
    expect(changeBarLength(20)).toBeLessThan(changeBarLength(180));
    expect(changeBarLength(180)).toBeLessThan(changeBarLength(300));
    // Log, not linear: +20 % already takes about a third of the arm, +180 % about 80 %.
    expect(changeBarLength(20) / CHANGE_BAR_ARM).toBeGreaterThan(0.4);
    expect(changeBarLength(180) / CHANGE_BAR_ARM).toBeGreaterThan(0.85);
    // Symmetric: the side, not the length, carries the sign.
    expect(changeBarLength(-18.4)).toBe(changeBarLength(18.4));
  });

  test("direction by side: up grows right of the centre tick, down grows left", () => {
    const up = changeBarGlyph(42);
    const down = changeBarGlyph(-42);
    const bar = (g: GlyphSpec) => g.parts.find((p) => p.k === "path")!;
    expect((bar(up) as { d: string }).d).toMatch(/^M28 2h/);
    expect((bar(down) as { d: string }).d).toMatch(/^M28 2h-/);
    expect((bar(up) as { fill: string }).fill).toBe("good");
    expect((bar(down) as { fill: string }).fill).toBe("critical");
  });

  test("a caret past +300 %, and the exact value", () => {
    expect(changeBarGlyph(186.4).value).toBe("+186.4%");
    expect(changeBarGlyph(-18.4).value).toBe("−18.4%");
    expect(changeBarGlyph(0).value).toBe("0.0%");
    expect(changeBarGlyph(450).parts.filter((p) => p.k === "path")).toHaveLength(2);
    expect(changeBarGlyph(250).parts.filter((p) => p.k === "path")).toHaveLength(1);
  });
});

describe("$ volume pills (owner decision 6: $250K / $1M / $10M / $50M+)", () => {
  test("cut points are inclusive", () => {
    expect(dollarVolumeLevel(249_999)).toBe(0);
    expect(dollarVolumeLevel(250_000)).toBe(1);
    expect(dollarVolumeLevel(999_999)).toBe(1);
    expect(dollarVolumeLevel(1e6)).toBe(2);
    expect(dollarVolumeLevel(10e6)).toBe(3);
    expect(dollarVolumeLevel(49.9e6)).toBe(3);
    expect(dollarVolumeLevel(50e6)).toBe(4);
    expect(dollarVolumeLevel(Number.NaN)).toBe(0);
  });
  test("fills from the bottom; value is compact dollars", () => {
    const g = dollarVolumeGlyph(12e6);
    expect(g.parts.map((_, i) => fill(g, i))).toEqual(["dim", "dim", "dim", "raised"]);
    expect(g.value).toBe("$12.0M");
    expect(compactDollars(640e3)).toBe("$640K");
    expect(compactDollars(1.2e9)).toBe("$1.2B");
  });
});

describe("time ring", () => {
  test("arc is the time left; fresh under a minute; stale is empty and slashed", () => {
    const fresh = ageRingGlyph(20_000, "Flag");
    expect(fresh.value).toBe("just now");
    expect(fresh.parts.some((p) => p.k === "circle" && p.fill === "accent" && p.pulse)).toBe(true);
    const half = ageRingGlyph(30 * 60_000, "Flag");
    const arc = half.parts.find((p) => p.k === "circle" && p.dash) as { dash: [number, number] };
    expect(arc.dash[0] / arc.dash[1]).toBeCloseTo(0.5, 2);
    expect(ageRingGlyph(2 * 60 * 60_000, "Flag").parts.some((p) => p.k === "circle" && p.dash)).toBe(false);
    const stale = timeRingGlyph(0, "last trade 12m ago", "Price is stale", { stale: true });
    expect(stale.kind).toBe("stale");
    expect(stale.parts.some((p) => p.k === "path")).toBe(true);
    expect(agoText(65 * 60_000)).toBe("1h 05m ago");
  });
});

describe("momentum shapes (owner decision 4: shapes replace the word)", () => {
  test("every server state has its own shape and name", () => {
    const shapes = MOMENTUM_KINDS.map((k) => JSON.stringify(momentumGlyph(k).parts));
    expect(new Set(shapes).size).toBe(MOMENTUM_KINDS.length);
    expect(momentumGlyph("breaking_out").value).toBe("Breaking out");
    expect(momentumGlyph("breaking_out").pulse).toBe(true);
    expect(momentumGlyph("running").ink).toBe("accent");
    expect(momentumGlyph("building").ink).toBe("warning");
    // Absent or unknown = watching (rocket.ts: absent state = watching).
    expect(momentumGlyph(undefined).value).toBe("Watching");
    expect(momentumGlyph("since 9:44", "").label).toBe("Momentum");
    expect(momentumGlyph("pullback", "since 9:28 AM").label).toBe("Momentum · since 9:28 AM");
  });
});

describe("outcome race (resolved only)", () => {
  test("positions: stop arm left, target arm right, capped at +30 / −5", () => {
    expect(raceX(0)).toBe(10);
    expect(raceX(-5)).toBe(0);
    expect(raceX(-40)).toBe(0);
    expect(raceX(30)).toBe(30);
    expect(raceX(80)).toBe(30);
    expect(raceX(10)).toBeCloseTo(16.67, 2);
  });
  test("the end reached is filled in the outcome's tone, value is the tag", () => {
    const win = outcomeRaceGlyph(30, "good", "+30% before −5% ✓");
    const dot = win.parts.at(-1) as { cx: number; fill: string };
    expect(dot.cx).toBe(30);
    expect(dot.fill).toBe("good");
    const loss = outcomeRaceGlyph(-5, "loss", "−5% first");
    expect((loss.parts.at(-1) as { cx: number; fill: string }).fill).toBe("critical");
    expect((loss.parts.at(-1) as { cx: number }).cx).toBe(0);
    expect(loss.value).toBe("−5% first");
  });
});

describe("Runners record", () => {
  test("one dot per flag, filled where it rocketed; capped strip", () => {
    const g = recordGlyph(3, 11)!;
    expect(g.parts).toHaveLength(11);
    expect(g.parts.filter((p) => (p as { fill: string }).fill === "good")).toHaveLength(3);
    expect(g.value).toBe("3 of 11 rocketed today");
    expect(recordGlyph(0, 0)).toBeNull();
    const big = recordGlyph(10, 40)!;
    expect(big.parts).toHaveLength(RECORD_MAX_DOTS);
    expect(big.parts.filter((p) => (p as { fill: string }).fill === "good")).toHaveLength(5);
  });
});

describe("Halt watcher glyphs", () => {
  test("chevrons by points per second", () => {
    expect(riseChevrons(10, 60)).toBe(1);
    expect(riseChevrons(31, 45)).toBe(2);
    expect(riseChevrons(45, 30)).toBe(3);
    expect(riseChevrons(5, 0)).toBe(1);
  });
  test("chevrons point the side's way", () => {
    const up = pressureRiseGlyph(45, 30, "bull");
    const down = pressureRiseGlyph(31, 45, "bear");
    expect((up.parts[0] as { d: string }).d).toContain("l4-3.2");
    expect((down.parts[0] as { d: string }).d).toContain("l4 3.2");
    expect(up.value).toBe("+45 in 30s");
  });
  test("LULD band: wall on top for limit-up, bottom for limit-down; touching at the band", () => {
    expect(bandGap(0)).toBe(0);
    expect(bandGap(5)).toBe(1);
    expect(bandGap(50)).toBe(1);
    expect(bandGap(1.3)).toBeLessThan(bandGap(3));
    const up = luldBandGlyph(1.3, "bull", "Upper band $3.00");
    const down = luldBandGlyph(0.4, "bear", "Lower band $0.2201");
    expect((up.parts[1] as { y: number }).y).toBe(0);
    expect((down.parts[1] as { y: number }).y).toBe(14);
    expect(luldBandGlyph(0, "bull", "").value).toBe("at the band");
    expect((luldBandGlyph(0, "bull", "").parts[2] as { pulse?: boolean }).pulse).toBe(true);
    expect(up.value).toBe("1.3% to go");
  });
  test("gauge end dot sits on the arc at the reading", () => {
    expect(gaugeEnd(0)).toEqual({ x: GAUGE.cx - GAUGE.r, y: GAUGE.cy });
    expect(gaugeEnd(100)).toEqual({ x: GAUGE.cx + GAUGE.r, y: GAUGE.cy });
    expect(gaugeEnd(50).x).toBeCloseTo(GAUGE.cx, 1);
    expect(gaugeEnd(50).y).toBeCloseTo(GAUGE.cy - GAUGE.r, 1);
  });
});

describe("other glyphs", () => {
  test("burst progress against the typical +18 %", () => {
    expect(burstProgress(9)).toBe(0.5);
    expect(burstProgress(40)).toBe(1);
    expect(burstProgress(-3)).toBe(0);
  });
  test("every detector family has a distinct pictogram", () => {
    const shapes = FAMILY_KINDS.map((f) => JSON.stringify(familyGlyph(f).parts));
    expect(new Set(shapes).size).toBe(FAMILY_KINDS.length);
    expect(familyGlyph("range_breakout").value).toBe("Range breakout");
    expect(familyGlyph("new_thing").value).toBe("new thing");
  });
  test("alert proximity: 1 at the level, 0 at 15 % away or past it on the wrong side", () => {
    expect(alertProximity(5, 5, "above")).toBe(1);
    expect(alertProximity(4.25, 5, "above")).toBe(0);
    expect(alertProximity(4.82, 5, "above")).toBeCloseTo(0.76, 2);
    expect(alertProximity(1.37, 1.2, "below")).toBeCloseTo(0.06, 2);
  });
  test("sessions read as names", () => {
    expect(sessionsGlyph([true, true, false]).value).toBe("pre, regular");
    expect(sessionsGlyph([false, false, false]).value).toBe("none");
  });
  test("accessible name carries the exact value; values lines lead with the price", () => {
    expect(glyphAria(changeBarGlyph(3.1))).toBe("Day change vs previous close: +3.1%");
    const lines = valueLines("4.82", "Price", [changeBarGlyph(186.4), null, false, dollarVolumeGlyph(48.2e6)]);
    expect(lines.map((l) => l.value)).toEqual(["4.82", "+186.4%", "$48.2M"]);
    expect(glyphPct(-0.04)).toBe("0.0%");
  });
});

describe("palette and theme setting", () => {
  test("both palettes define every token", () => {
    expect(Object.keys(LIGHT_PALETTE).sort()).toEqual(Object.keys(DARK_PALETTE).sort());
  });
  test("theme preference parses and resolves", () => {
    expect(parseThemePref("light")).toBe("light");
    expect(parseThemePref("nope")).toBe("system");
    expect(parseThemePref(undefined)).toBe("system");
    expect(resolveTheme("system", true)).toBe("dark");
    expect(resolveTheme("system", false)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
  });
});
