import { describe, expect, test } from "bun:test";
import { detectionSnapshotView, EMPTY_DETECTION, type DetectionCoreEpisode, type DetectionMessage, type DetectionState } from "./detection.ts";
import { detectionItemCount, detectionView, detectionViewCounts, BOTTOM_PANELS, DEFAULT_PANEL_ORDER, dropPanel, knownPanels, PANEL_LABEL, panelOnPage, parsePanelOrder, samePanelOrder, swapPanels, panelsSettled, rocketItemCount, rocketSectionCounts, rossItemCount, SIDE_PANELS, spansPair, SWITCH_PANELS, TAPE_PANEL, visiblePanels } from "./panels.ts";
import { EMPTY_ROCKET, type RocketPanelWire, type RocketState } from "./rocket.ts";
import { EMPTY_ROSS, type RossState } from "./ross.ts";
import type { RossPanelWire } from "./protocol.ts";

const ross = (rows: number, patch: Partial<RossState> = {}): RossState => ({ ...EMPTY_ROSS, enabled: true, connected: true, panel: { rows: Array.from({ length: rows }, () => ({})) } as unknown as RossPanelWire, ...patch });
const rocketRows = (bursts: number, flags: number) => [
  ...Array.from({ length: bursts }, (_, i) => ({ id: `b${i}`, kind: "burst", burst: {} })),
  ...Array.from({ length: flags }, (_, i) => ({ id: `f${i}` })),
];
const rocket = (bursts: number, flags: number, patch: Partial<RocketState> = {}): RocketState => ({ ...EMPTY_ROCKET, enabled: true, connected: true, panel: { rows: rocketRows(bursts, flags) } as unknown as RocketPanelWire, ...patch });

const episode = (symbol: string, state: string, terminal = false): DetectionCoreEpisode => ({
  episode_id: `fixture/${symbol}/micro/1`, family: "micro_pullback", variant: "micro_pullback_v0", policy: "detection-v0@test", symbol, instrument: symbol, trading_date: "2026-10-16", segment: "2026-10-16/regular", state, default_visible: true,
  first_detected_at: 100, first_bar_end: 98, last_material_seq: 1, last_material_at: 100, base_secs: 15, fidelity: "Synthetic", warmup: false, parent_episode_id: null, related_episode_ids: [], context: null, levels: [], anchors: null, recognition: null, checks: [],
  current: { price: 3_340_000, price_exec: 101, price_age_ms: 25, stale: false }, resolution: terminal ? { state, at: 100, reason: "done" } as unknown as DetectionCoreEpisode["resolution"] : null,
});
const detection = (active: DetectionCoreEpisode[], recent: DetectionCoreEpisode[], patch: Partial<DetectionState> = {}): DetectionState => {
  const m: DetectionMessage = { type: "detection.snapshot", enabled: true, source: "fixture", runEpoch: "fixture:1", cursor: 1, snapshot: { schema: 1, run_id: "fixture", source: "fixture", fidelity: "Synthetic", policy: "detection-v0@test", experimental: true, alerts_enabled: false, cursor: 1, bar_end: 98, cutoff: 100, as_of: 102, symbols: [], active, recent, data_status: { global_interruption: null, disabled_reason: null }, telemetry: { transitions_dropped: 0 } }, transitions: [], history: { capacity: 2048, dropped: 0, first_sequence: null, last_sequence: null }, telemetry: { engine: { transitions_dropped: 0, recent_dropped: 0 }, journal_queue_dropped: 0, journal_write_errors: 0 }, profile: { price_min_micros: 100_000, price_max_micros: 25_000_000, research_min_micros: 150_000, research_max_micros: 25_000_000 }, experimental: true, alertsEnabled: false };
  return { ...EMPTY_DETECTION, enabled: true, connected: true, snapshot: detectionSnapshotView(m), frame: m, ...patch };
};

describe("hide-when-empty item counts (owner, 2026-10-22)", () => {
  test("Ross: rows only while on; off, unknown and empty are all 0", () => {
    expect(rossItemCount(ross(3))).toBe(3);
    expect(rossItemCount(ross(0))).toBe(0);
    expect(rossItemCount(EMPTY_ROSS)).toBe(0);
    expect(rossItemCount({ ...EMPTY_ROSS, enabled: false })).toBe(0);
  });

  test("reconnecting keeps the last known rows counted, so a panel does not flash out", () => {
    expect(rossItemCount(ross(2, { connected: false }))).toBe(2);
    expect(rocketItemCount(rocket(1, 1, { connected: false }))).toBe(2);
    expect(detectionItemCount(detection([episode("AAA", "armed")], [], { connected: false, resyncing: true }))).toBe(1);
  });

  test("Runners: bursts and flags counted apart, each section hidden at 0", () => {
    expect(rocketSectionCounts(rocket(2, 0))).toEqual({ bursts: 2, flags: 0 });
    expect(rocketSectionCounts(rocket(0, 3))).toEqual({ bursts: 0, flags: 3 });
    expect(rocketItemCount(rocket(0, 0))).toBe(0);
    expect(rocketItemCount({ ...EMPTY_ROCKET, enabled: false })).toBe(0);
  });

  test("Runners: fading rows are not counted, so a panel of fades is hidden", () => {
    const s = rocket(1, 2);
    const rows = s.panel!.rows.map((r, i) => (i === 0 ? r : { ...r, state: "fading" as const }));
    expect(rocketSectionCounts({ ...s, panel: { ...s.panel!, rows } })).toEqual({ bursts: 1, flags: 0 });
    const allFading = s.panel!.rows.map((r) => ({ ...r, state: "fading" as const }));
    expect(rocketItemCount({ ...s, panel: { ...s.panel!, rows: allFading } })).toBe(0);
  });

  test("Signals: Active and Recent counted apart; off is 0", () => {
    const s = detection([episode("AAA", "armed")], [episode("BBB", "invalidated", true)]);
    const c = detectionViewCounts(s);
    expect(c.active).toBe(1);
    expect(c.recent).toBe(1);
    expect(detectionItemCount({ ...s, enabled: false })).toBe(0);
    expect(detectionItemCount(EMPTY_DETECTION)).toBe(0);
  });

  test("Signals' view toggle only while both views have rows; an empty view falls to the other", () => {
    expect(detectionView(true, { active: 2, recent: 1 })).toEqual({ recent: true, showToggle: true });
    expect(detectionView(false, { active: 2, recent: 1 })).toEqual({ recent: false, showToggle: true });
    expect(detectionView(true, { active: 2, recent: 0 })).toEqual({ recent: false, showToggle: false });
    expect(detectionView(false, { active: 0, recent: 3 })).toEqual({ recent: true, showToggle: false });
    expect(detectionView(false, { active: 0, recent: 0 }).showToggle).toBe(false);
  });
});

describe("dashboard panels (web)", () => {
  test("a panel with 0 items is not shown; each group keeps its fixed order", () => {
    expect(visiblePanels(SIDE_PANELS, { favorites: 0, signals: 2, gainers: 5 })).toEqual(["signals", "gainers"]);
    expect(visiblePanels(SIDE_PANELS, { favorites: 3 })).toEqual(["favorites"]);
    expect(visiblePanels(BOTTOM_PANELS, { hot: 1, ross: 2, rocket: 0, halt: 1 })).toEqual(["ross", "halt", "hot"]);
    expect(visiblePanels(BOTTOM_PANELS, {})).toEqual([]);
  });

  test("a panel switched off is not shown however much it holds; all of them off leaves none", () => {
    expect(visiblePanels(SIDE_PANELS, { signals: 2, gainers: 5 }, ["signals"])).toEqual(["gainers"]);
    expect(visiblePanels(SIDE_PANELS, { signals: 2, gainers: 5 }, ["signals", "gainers", "ai"])).toEqual([]);
  });

  test("live-only panels are not offered for practice, nor past trades for the dashboard", () => {
    const all = [...SIDE_PANELS, ...BOTTOM_PANELS];
    expect(all.filter((p) => !panelOnPage(p, "practice"))).toEqual(["ai", "watch"]);
    expect(all.filter((p) => !panelOnPage(p, "dashboard"))).toEqual(["trades"]);
  });

  test("time & sales has a switch, on practice only, and no place among the panels that move", () => {
    expect(SWITCH_PANELS.filter((p) => p === TAPE_PANEL)).toHaveLength(1);
    expect(PANEL_LABEL[TAPE_PANEL]).toBe("Time & sales");
    expect([panelOnPage(TAPE_PANEL, "practice"), panelOnPage(TAPE_PANEL, "dashboard")]).toEqual([true, false]);
    expect(knownPanels([...DEFAULT_PANEL_ORDER.side, ...DEFAULT_PANEL_ORDER.bottom, TAPE_PANEL])).not.toContain(TAPE_PANEL);
  });

  test("the lone last item of an odd group (a single panel too) spans the pair; never in an even group", () => {
    expect(spansPair(2, 3)).toBe(true);
    expect(spansPair(1, 3)).toBe(false);
    expect(spansPair(0, 1)).toBe(true);
    expect(spansPair(3, 4)).toBe(false);
  });

  test("settled once every present channel has said whether it is on", () => {
    expect(panelsSettled([true, false, undefined])).toBe(true);
    expect(panelsSettled([true, null])).toBe(false);
    expect(panelsSettled([])).toBe(true);
  });
});

describe("the arrangement: a panel moves into the other group (owner, 2026-12-30)", () => {
  const order = { side: ["a", "b"], bottom: ["c", "d", "e"] };
  test("it goes in beside the anchor, or at the end, and nothing leaves in return", () => {
    expect(dropPanel(order, "c", { group: "side", anchor: "a", after: true })).toEqual({ side: ["a", "c", "b"], bottom: ["d", "e"] });
    expect(dropPanel(order, "a", { group: "bottom", anchor: "d" })).toEqual({ side: ["b"], bottom: ["c", "a", "d", "e"] });
    expect(dropPanel(order, "d", { group: "side" })).toEqual({ side: ["a", "b", "d"], bottom: ["c", "e"] });
    expect(dropPanel({ side: [], bottom: ["c"] }, "c", { group: "side" })).toEqual({ side: ["c"], bottom: [] });
  });

  test("on a panel's place the two swap; there and back is where it started", () => {
    expect(dropPanel(order, "c", { swap: "e" })).toEqual({ side: ["a", "b"], bottom: ["e", "d", "c"] });
    expect(dropPanel(dropPanel(order, "c", { group: "side", anchor: "b" }), "c", { group: "bottom", anchor: "d" })).toEqual(order);
  });

  test("a move that makes no sense changes nothing", () => {
    expect(dropPanel(order, "nope", { group: "side" })).toBe(order);
    expect(dropPanel(order, "a", { group: "side", anchor: "a" })).toBe(order);
    expect(dropPanel(order, "c", { group: "side", anchor: "d" })).toBe(order);
  });

  test("what was moved is read back as it was saved, with a whole group emptied too", () => {
    const all = DEFAULT_PANEL_ORDER.side.reduce((o, id) => dropPanel(o, id, { group: "bottom" }), DEFAULT_PANEL_ORDER);
    expect(all.side).toEqual([]);
    expect(parsePanelOrder(JSON.parse(JSON.stringify(all)))).toEqual(all);
  });
});

describe("the arrangement: two panels swap places (owner, 2026-12-26)", () => {
  const all = [...SIDE_PANELS, ...BOTTOM_PANELS].sort();
  const flat = (o: { side: readonly string[]; bottom: readonly string[] }) => [...o.side, ...o.bottom];

  test("within a group and across the two: only those two move, and swapping again undoes it", () => {
    const within = swapPanels(DEFAULT_PANEL_ORDER, "favorites", "gainers");
    expect(within).toEqual({ side: ["opportunities", "ai", "gainers", "signals", "favorites"], bottom: BOTTOM_PANELS });
    const across = swapPanels(DEFAULT_PANEL_ORDER, "signals", "hot");
    expect(across.side).toEqual(["opportunities", "ai", "favorites", "hot", "gainers"]);
    expect(across.bottom).toEqual(["pending", "watch", "ross", "hod", "rocket", "halt", "signals", "trades"]);
    expect(samePanelOrder(swapPanels(across, "signals", "hot"), DEFAULT_PANEL_ORDER)).toBe(true);
  });

  test("onto itself, or with a panel that is not there: nothing changes", () => {
    expect(swapPanels(DEFAULT_PANEL_ORDER, "hot", "hot")).toBe(DEFAULT_PANEL_ORDER);
    expect(swapPanels(DEFAULT_PANEL_ORDER, "hot", "nope")).toBe(DEFAULT_PANEL_ORDER);
  });

  test("a hidden or empty panel keeps its place while others swap around it", () => {
    const o = swapPanels(DEFAULT_PANEL_ORDER, "ross", "rocket");
    expect(visiblePanels(knownPanels(o.bottom), { ross: 1, rocket: 1, hot: 1 })).toEqual(["rocket", "ross", "hot"]);
    expect(visiblePanels(knownPanels(o.bottom), { ross: 1, rocket: 1, hot: 1, hod: 1 })).toEqual(["rocket", "hod", "ross", "hot"]);
  });

  test("absent or junk documents read as the default", () => {
    for (const raw of [undefined, null, 7, "x", ["a"], {}, { side: "ai", bottom: 3 }, { side: [null, 4, "", {}] }]) expect(parsePanelOrder(raw)).toEqual(DEFAULT_PANEL_ORDER);
  });

  test("whatever is stored, every known panel comes out exactly once", () => {
    for (const raw of [{ side: ["hot", "hot", "ai"], bottom: ["ai", "hot"] }, { side: all }, { bottom: all }, { side: ["x".repeat(41), "hot"] }]) {
      const o = parsePanelOrder(raw);
      expect(knownPanels(flat(o)).sort()).toEqual(all as never);
    }
    // Opportunities is new to it, and first by default.
    expect(parsePanelOrder({ side: ["hot", "ai"], bottom: ["ai", "hot"] }).side.slice(0, 3)).toEqual(["opportunities", "hot", "ai"]);
  });

  test("a panel added after the document was saved appears after its default neighbour", () => {
    const saved = swapPanels(DEFAULT_PANEL_ORDER, "ross", "hot");
    const old = { side: saved.side.filter((p) => p !== "ai"), bottom: saved.bottom.filter((p) => p !== "hod" && p !== "trades") };
    const o = parsePanelOrder(old);
    expect(o.side).toEqual(SIDE_PANELS);
    // `hod` follows Ross by default, and Ross is now where Hot stocks was; Trades goes after Hot stocks.
    expect(o.bottom).toEqual(["pending", "watch", "hot", "trades", "rocket", "halt", "ross", "hod"]);
    // A default arrangement saved before the panel existed is still the default.
    expect(samePanelOrder(parsePanelOrder({ side: SIDE_PANELS, bottom: BOTTOM_PANELS.filter((p) => p !== "hod") }), DEFAULT_PANEL_ORDER)).toBe(true);
  });

  test("a newer build's panel keeps its place through a swap here, and is not drawn or counted as a change", () => {
    const o = parsePanelOrder({ side: SIDE_PANELS, bottom: ["fromNewerBuild", ...BOTTOM_PANELS] });
    expect(samePanelOrder(o, DEFAULT_PANEL_ORDER)).toBe(true);
    const s = swapPanels(o, "ai", "hot");
    expect(s.bottom[0]).toBe("fromNewerBuild");
    expect(knownPanels(s.bottom)).not.toContain("fromNewerBuild" as never);
  });
});
