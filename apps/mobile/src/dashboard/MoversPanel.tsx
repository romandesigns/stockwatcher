import { formatEtTime, formatPrice } from "@stockwatcher/chart-core";
import { themed, Icon, Segmented, UI, useThemeVersion } from "@stockwatcher/chart-native";
import {
  DEFAULT_MOVER_SORT,
  GAINERS_PICK_LABEL,
  GAINERS_PICK_SHORT,
  GAINERS_PICKS,
  gainersRange,
  gainersView,
  liveSession,
  parseGainersPick,
  pickSession,
  type GainersPick,
  type MoversState,
  MOVER_SORT_KEYS,
  MOVER_SORT_ICON,
  MOVER_SORT_LABEL,
  moverLine,
  moverRowGlyphs,
  moverRowMarks,
  sideTriangleGlyph,
  moversCount,
  moversRows,
  nextMoverSort,
  parseMoverSort,
  rocketNow,
  runnersBySymbol,
  sortMovers,
  type MoverRowWire,
  type MoversChannel,
  type MoversList,
  type MoverSort,
  type MoverSortKey,
  type RocketChannel,
  type RocketRowWire,
} from "@stockwatcher/shared";
import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import { useMovers, useRocket } from "../feed/hooks";
import { Collapse } from "../motion/Collapse";
import { getPreference, setPreference } from "../storage/preferences";
import { fonts } from "../theme";
import { StarToggle } from "../ui/StarToggle";
import { Glyph } from "../glyphs/Glyph";
import { useRowPress } from "../glyphs/ValuesSheet";
import { Flame, MarksLine, RowLine, useWall } from "./RowMarks";

const hhmm = (ms: number) => formatEtTime(ms);

export type MoversKind = "gainers" | "hot";

const TITLE: Record<MoversKind, string> = { gainers: "Top Gainers", hot: "Hot stocks" };
/** What each list is, under its title (the definitions live in crates/server/src/movers.rs). */
const CAPTION: Record<MoversKind, string> = { gainers: "% today · $250K+", hot: "$ volume today" };

/** Rows a list shows before "Show all": the dashboard is one scroll, so 25 a list would bury the cards under it. */
export const MOVERS_PREVIEW = 8;
/** The card's gap between its blocks, which a closed section must cancel (Collapse). */
const CARD_GAP = 6;
/** Below this card width the sort control takes its own line, filled (the Fold's cover screen). */
const SORT_INLINE_MIN = 440;
/** Below this row width the day line moves under the numbers, so every row still draws it. */
const NARROW_ROW = 340;

const SORT_PREF = (kind: MoversKind) => `moversSort.${kind}`;

/** The panel's sort, kept on this phone (a screen preference, never synced: the web keeps its own). */
function useMoverSort(kind: MoversKind): [MoverSort, (key: MoverSortKey) => void] {
  const [sort, setSort] = useState<MoverSort>(DEFAULT_MOVER_SORT);
  useEffect(() => {
    let live = true;
    void getPreference<unknown>(SORT_PREF(kind))
      .then((raw) => {
        if (live && raw !== null) setSort(parseMoverSort(raw));
      })
      .catch(() => {
        // Storage unavailable: the default order, and the choice lasts this session.
      });
    return () => {
      live = false;
    };
  }, [kind]);
  const press = useCallback(
    (key: MoverSortKey) =>
      setSort((cur) => {
        const next = nextMoverSort(cur, key);
        void setPreference(SORT_PREF(kind), next).catch(() => {});
        return next;
      }),
    [kind],
  );
  return [sort, press];
}

const PICK_PREF = "gainersSession";

/**
 * The Top Gainers session pick, kept on this phone like the sort (a screen preference, never
 * synced), and told to the movers channel (`setSession`) whenever it changes so the server sends
 * that session's list (crates/server/src/movers.rs); "day" follows none.
 */
function useGainersPick(channel: MoversChannel, on: boolean): [GainersPick, (p: GainersPick) => void] {
  const [pick, setPick] = useState<GainersPick>("day");
  useEffect(() => {
    if (!on) return;
    let live = true;
    void getPreference<unknown>(PICK_PREF)
      .then((raw) => {
        if (live && raw !== null) setPick(parseGainersPick(raw));
      })
      .catch(() => {
        // Storage unavailable: Day, and the choice lasts this session.
      });
    return () => {
      live = false;
    };
  }, [on]);
  useEffect(() => {
    if (on) channel.setSession?.(pickSession(pick));
  }, [channel, on, pick]);
  const choose = useCallback((p: GainersPick) => {
    setPick(p);
    void setPreference(PICK_PREF, p).catch(() => {});
  }, []);
  return [pick, choose];
}

/**
 * The session switch under the Top Gainers title (owner, 2026-12-02; the design's phone board):
 * Day / Night / Pre / Reg / After, the picked one raised one surface step (never accent), a small
 * good-green dot on the session open now; 44 dp tall. The range goes on the caption line under it.
 */
function SessionSwitch({ pick, state, onPick }: { pick: GainersPick; state: MoversState; onPick: (p: GainersPick) => void }) {
  useThemeVersion();
  const live = liveSession(state);
  return (
    <View style={styles.switchTrack} accessibilityRole="radiogroup" accessibilityLabel="Trading session">
      {GAINERS_PICKS.map((p) => {
        const on = p === pick;
        const isLive = p !== "day" && p === live;
        const what = p === "day" ? "change against the previous close" : `${gainersRange(state, p)} ET`;
        return (
          <Pressable
            key={p}
            accessibilityRole="radio"
            accessibilityState={{ selected: on }}
            accessibilityLabel={`${GAINERS_PICK_LABEL[p]}, ${what}${isLive ? ", live now" : ""}`}
            onPress={() => onPick(p)}
            style={[styles.switchSegment, on && styles.switchOn]}
          >
            {isLive && <View style={styles.liveDot} />}
            <Text style={[styles.switchText, { color: on ? UI.text : UI.textDim }]}>{GAINERS_PICK_SHORT[p]}</Text>
          </Pressable>
        );
      })}
    </View>
  );
}

const DIR_WORDS: Record<MoverSortKey, [string, string]> = {
  dv: ["most traded first", "least traded first"],
  chg: ["biggest move first", "smallest move first"],
  price: ["highest price first", "lowest price first"],
  symbol: ["A to Z", "Z to A"],
};

/**
 * The sort as the app's segmented control (chart-native Segmented, as Signals and Insights use):
 * one segment per key, the active one raised (never accent) with a chevron for its direction
 * (down: the key's natural order, strongest first; up: reversed). Pressing the active segment
 * again flips it (shared nextMoverSort).
 */
function SortControl({ kind, sort, onPress, fill }: { kind: MoversKind; sort: MoverSort; onPress: (key: MoverSortKey) => void; fill: boolean }) {
  useThemeVersion();
  return (
    <Segmented
      fill={fill}
      value={sort.key}
      onChange={onPress}
      options={MOVER_SORT_KEYS.map((k) => {
        const on = sort.key === k;
        return {
          value: k,
          icon: (
            <>
              <Icon name={MOVER_SORT_ICON[k]} color={on ? UI.text : UI.textDim} size={15} />
              {on && <Icon name={sort.dir === 1 ? "chevronDown" : "chevronUp"} color={UI.text} size={10} />}
            </>
          ),
          a11y: on ? `${TITLE[kind]} sorted by ${MOVER_SORT_LABEL[k]}, ${DIR_WORDS[k][sort.dir === 1 ? 0 : 1]}. Press to reverse` : `Sort ${TITLE[kind]} by ${MOVER_SORT_LABEL[k]}`,
        };
      })}
    />
  );
}

/**
 * Top Gainers, and Hot stocks as two sections, Bull and Bear, on the phone (owner, 2026-10-30;
 * the web's apps/web/src/dashboard/MoversPanel.tsx). The lists are ranked on the server once a
 * tick for every client and pushed over the movers channel (crates/server/src/movers.rs; shared
 * movers.ts folds the frames, sorts and draws the line), so the phone never holds the whole quote
 * board for them: the day's biggest % gainers with $250K+ behind them, and the most traded names
 * up and down on the day, all $0.10–$25 with at least 100 prints, 25 each.
 *
 * Each card has its own sort ($ volume by default, %, price, ticker; press the active key again to
 * reverse it), kept on this phone. A list shows its first rows and opens the rest on "Show all"
 * (the dashboard is one scroll). Nothing empty is drawn (owner, 2026-10-22; shared moversCount):
 * no card while its lists are empty, no Bull or Bear section without rows; each opens and closes
 * by its real height (Collapse: layout, not a transform, so taps stay true). A reconnect keeps the
 * last rows, dimmed.
 *
 * One row per name in the lighter-row language (Favorites): flame, ticker, price, day change, the
 * live day line (the same RowLine: 30 s closes from 04:00 ET with the live price as its end, the
 * previous close dotted, the last minute as a tail), dollar volume, the star; the Runners path on
 * the marks line. Since 2026-12-06 ("visual, not numeric") the day change is the Δ bar (log scale,
 * right = up), the dollar volume four pills ($250K / $1M / $10M / $50M+), HALTED a pause glyph, the
 * Bull / Bear heads up / down triangles; the price stays as the one number, dimmed, and is the
 * first thing a narrow row drops (shared rowGlyphs.ts moverRowGlyphs, the web's same glyphs).
 * Tapping a row opens its chart; press and hold opens its values sheet (Copy ticker inside). Rows are memoized on their wire object, which the channel keeps for a row an update did
 * not touch, so a frame re-renders only the rows it changed.
 *
 * Top Gainers by trading session (owner, 2026-12-02; the web panel's twin): a switch under the
 * title picks Day (the list as it always was) or one session of the trading day, whose list the
 * server ranks from the session's first trade with its own volume and line. The overnight session
 * (20:00-04:00 ET) belongs to the day it ends on. A picked session that is empty keeps the card up
 * with one line saying when it opens (shared gainersView, moversCount).
 */
export function MoversPanel({ kind, channel, runners, onPick, reducedMotion, gap = 0 }: { kind: MoversKind; channel: MoversChannel; runners: RocketChannel; onPick: (symbol: string) => void; reducedMotion: boolean; gap?: number }) {
  useThemeVersion();
  const state = useMovers(channel);
  const rocket = useRocket(runners);
  const wall = useWall(15_000, rocket.serverEvents === true);
  const nowMs = rocketNow(rocket, wall);
  const byRunner = useMemo(() => runnersBySymbol(rocket), [rocket]);
  const [sort, pressSort] = useMoverSort(kind);
  const [pick, choosePick] = useGainersPick(channel, kind === "gainers");
  const gainers = kind === "gainers" ? gainersView(state, pick) : null;
  const [width, setWidth] = useState(0);
  const reconnecting = !state.connected && state.rows !== null;
  const section = (list: MoversList) => sortMovers(moversRows(state, list), sort, list);
  const inlineSort = width >= SORT_INLINE_MIN;
  // The rows' own width: the card's, less its horizontal padding.
  const rowWidth = Math.max(0, width - 16);
  return (
    <Collapse open={moversCount(state, kind) > 0} reducedMotion={reducedMotion} gap={gap}>
      <View style={styles.card} accessibilityLabel={TITLE[kind]} onLayout={(e) => setWidth(e.nativeEvent.layout.width)}>
        <View style={styles.head}>
          <Text accessibilityRole="header" style={styles.title}>
            {TITLE[kind]}
          </Text>
          <Text style={styles.caption} numberOfLines={1}>
            {gainers && pick !== "day" ? "" : CAPTION[kind]}
          </Text>
          {gainers && <Text style={styles.count}>{gainers.rows.length}</Text>}
          {inlineSort && (
            <View style={styles.sortInline}>
              <SortControl kind={kind} sort={sort} onPress={pressSort} fill={false} />
            </View>
          )}
        </View>
        {!inlineSort && width > 0 && <SortControl kind={kind} sort={sort} onPress={pressSort} fill />}
        {gainers && <SessionSwitch pick={pick} state={state} onPick={choosePick} />}
        {gainers && pick !== "day" && (
          <Text style={styles.sessionCaption} numberOfLines={1}>
            {gainers.shortCaption}
          </Text>
        )}
        {reconnecting && (
          <Text accessibilityRole="alert" style={styles.stale}>
            Reconnecting · last known rows
          </Text>
        )}
        <View style={[styles.body, reconnecting && styles.dimmed]}>
          {gainers ? (
            gainers.note ? (
              <Text accessibilityRole="text" style={styles.note}>
                {gainers.note}
              </Text>
            ) : (
              <MoverList key={pick} label={pick === "day" ? "Top Gainers" : `Top Gainers, ${GAINERS_PICK_LABEL[pick]}`} rows={sortMovers(gainers.rows, sort, "gainers")} list="gainers" changeWord={gainers.changeWord} byRunner={byRunner} nowMs={nowMs} width={rowWidth} onPick={onPick} reducedMotion={reducedMotion} />
            )
          ) : (
            <>
              <MoverSection list="bull" rows={section("bull")} byRunner={byRunner} nowMs={nowMs} width={rowWidth} onPick={onPick} reducedMotion={reducedMotion} />
              <MoverSection list="bear" rows={section("bear")} byRunner={byRunner} nowMs={nowMs} width={rowWidth} onPick={onPick} reducedMotion={reducedMotion} />
            </>
          )}
        </View>
      </View>
    </Collapse>
  );
}

const SECTION: Record<"bull" | "bear", { title: string }> = { bull: { title: "Bull" }, bear: { title: "Bear" } };

/** One Hot stocks section: its triangle (up for Bull, down for Bear: told apart by shape, not only hue), title and count over its rows; closed while it has none. */
function MoverSection({ list, rows, byRunner, nowMs, width, onPick, reducedMotion }: { list: "bull" | "bear"; rows: MoverRowWire[]; byRunner: ReadonlyMap<string, RocketRowWire>; nowMs: number; width: number; onPick: (symbol: string) => void; reducedMotion: boolean }) {
  useThemeVersion();
  const s = SECTION[list];
  return (
    <Collapse open={rows.length > 0} reducedMotion={reducedMotion} gap={CARD_GAP}>
      <View style={styles.section} accessibilityLabel={s.title}>
        <View style={styles.sectionHead}>
          <Glyph g={sideTriangleGlyph(list)} testID={`section-${list}`} />
          <Text accessibilityRole="header" style={styles.sectionTitle}>
            {s.title}
          </Text>
          <Text style={styles.count}>{rows.length}</Text>
        </View>
        <MoverList label={s.title} rows={rows} list={list} byRunner={byRunner} nowMs={nowMs} width={width} onPick={onPick} reducedMotion={reducedMotion} />
      </View>
    </Collapse>
  );
}

/** A list's first rows, then the rest behind "Show all" (opened by its real height). */
function MoverList({ label, rows, list, changeWord = "today", byRunner, nowMs, width, onPick, reducedMotion }: { label: string; rows: MoverRowWire[]; list: MoversList; changeWord?: string; byRunner: ReadonlyMap<string, RocketRowWire>; nowMs: number; width: number; onPick: (symbol: string) => void; reducedMotion: boolean }) {
  useThemeVersion();
  const [all, setAll] = useState(false);
  const head = rows.slice(0, MOVERS_PREVIEW);
  const rest = rows.slice(MOVERS_PREVIEW);
  const row = (r: MoverRowWire) => <MoverRow key={r.symbol} row={r} list={list} changeWord={changeWord} runner={byRunner.get(r.symbol)} nowMs={nowMs} width={width} onPick={onPick} />;
  return (
    <View style={styles.rows} accessibilityLabel={`${label}, ${rows.length} rows`}>
      {head.map(row)}
      <Collapse open={all && rest.length > 0} reducedMotion={reducedMotion} gap={ROWS_GAP}>
        <View style={styles.rows}>{rest.map(row)}</View>
      </Collapse>
      {rest.length > 0 && (
        <Pressable accessibilityRole="button" accessibilityState={{ expanded: all }} accessibilityLabel={all ? `Show the first ${MOVERS_PREVIEW} of ${label}` : `Show all ${rows.length} of ${label}`} onPress={() => setAll((v) => !v)} style={({ pressed }) => [styles.more, pressed && { backgroundColor: UI.raised }]}>
          <Text style={styles.moreText}>{all ? "Show fewer" : `Show all ${rows.length}`}</Text>
          <Icon name={all ? "chevronUp" : "chevronDown"} color={UI.textDim} size={11} />
        </Pressable>
      )}
    </View>
  );
}

const ROWS_GAP = 6;

const MoverRow = memo(function MoverRow({ row: r, changeWord, runner, nowMs, width, onPick }: { row: MoverRowWire; list: MoversList; changeWord: string; runner: RocketRowWire | undefined; nowMs: number; width: number; onPick: (symbol: string) => void }) {
  useThemeVersion();
  const price = r.price / 1_000_000;
  const m = useMemo(() => moverRowMarks(price, runner, nowMs, hhmm, r.day_line), [price, runner, nowMs, r.day_line]);
  const g = useMemo(() => moverRowGlyphs(r, m, changeWord), [r, m, changeWord]);
  const press = useRowPress(r.symbol, () => onPick(r.symbol), g.values);
  const line = useMemo(() => moverLine(r), [r]);
  const shown = formatPrice(price);
  // The row chart takes about a quarter of the row beside the glyphs; on the narrowest rows (the
  // Fold's cover screen) it moves under them, beside the marks, and takes the room that is left.
  // The price is the first thing a narrow row drops (it stays in the values sheet).
  const narrow = width > 0 && width < NARROW_ROW;
  const showPrice = width === 0 || width >= PRICE_MIN_ROW;
  const chartW = narrow ? Math.max(72, width - 20 - 120) : Math.max(72, Math.min(160, Math.round(width * 0.26)));
  const color = line?.tone === "critical" ? UI.critical : UI.good;
  const chart = width > 0 ? <RowLine line={line} tail={m.tail} width={chartW} color={color} /> : null;
  const hasMarks = !!(m.path || m.pillars || m.rvol || m.news || m.zone || m.stage);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${r.symbol} ${shown}, ${g.change.value} ${changeWord}, ${g.dollarVolume.value} traded${r.halted ? ", halted" : ""}`}
      accessibilityHint="Opens its chart. Press and hold for its values"
      {...press}
      style={({ pressed }) => [styles.row, m.flame?.lit && { backgroundColor: UI.raised }, pressed && { backgroundColor: UI.raised }]}
    >
      <View style={styles.line}>
        <Flame flame={m.flame} />
        <Text style={styles.symbol}>{r.symbol}</Text>
        {showPrice && <Text style={styles.price}>{shown}</Text>}
        <Glyph g={g.change} testID="mover-change" />
        <Glyph g={g.halted} />
        <View style={styles.controls}>
          {!narrow && chart}
          <Glyph g={g.dollarVolume} testID="mover-dv" />
          <StarToggle symbol={r.symbol} />
        </View>
      </View>
      {(narrow || hasMarks) && (
        <View style={styles.bodyLine}>
          <View style={styles.marks}>
            <MarksLine marks={m} />
          </View>
          {narrow && chart}
        </View>
      )}
    </Pressable>
  );
});

/** Below this row width the price is dropped first (the canvas's container rule, ~13rem). */
const PRICE_MIN_ROW = 220;

const styles = themed(() => StyleSheet.create({
  card: { borderRadius: 14, backgroundColor: UI.panel, paddingVertical: 10, paddingHorizontal: 8, gap: CARD_GAP },
  head: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 4, minHeight: 24 },
  title: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  caption: { flexShrink: 1, color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular },
  count: { marginLeft: "auto", color: UI.textFaint, fontSize: 11, fontVariant: ["tabular-nums"] },
  sortInline: { marginLeft: "auto" },
  stale: { color: UI.warning, fontSize: 11, paddingHorizontal: 4, paddingBottom: 2 },
  dimmed: { opacity: 0.6 },
  body: { gap: CARD_GAP },
  section: { gap: 6 },
  sectionHead: { flexDirection: "row", alignItems: "center", gap: 6, paddingHorizontal: 4 },
  dot: { width: 6, height: 6, borderRadius: 3 },
  sectionTitle: { color: UI.textDim, fontSize: 12, fontFamily: fonts.semibold },
  rows: { gap: ROWS_GAP },
  row: { gap: 4, minHeight: 44, justifyContent: "center", paddingVertical: 8, paddingLeft: 10, paddingRight: 4, borderRadius: 10, backgroundColor: UI.row },
  line: { flexDirection: "row", alignItems: "center", gap: 7 },
  symbol: { color: UI.text, fontSize: 14, fontFamily: fonts.semibold },
  price: { color: UI.textDim, fontSize: 12.5, fontVariant: ["tabular-nums"] },
  small: { fontSize: 12, fontVariant: ["tabular-nums"] },
  strong: { fontFamily: fonts.semibold },
  basis: { color: UI.textFaint, fontSize: 9 },
  badge: { borderRadius: 4, paddingHorizontal: 5, paddingVertical: 1, backgroundColor: UI.warning },
  badgeText: { color: UI.accentFg, fontSize: 9, fontFamily: fonts.semibold },
  controls: { marginLeft: "auto", flexDirection: "row", alignItems: "center", gap: 6 },
  dollars: { fontSize: 12, fontVariant: ["tabular-nums"], fontFamily: fonts.regular },
  bodyLine: { flexDirection: "row", alignItems: "center", gap: 8 },
  marks: { flex: 1, minWidth: 0 },
  switchTrack: { flexDirection: "row", backgroundColor: UI.bg, borderRadius: 10, padding: 3, gap: 2 },
  switchSegment: { flex: 1, minHeight: 44, borderRadius: 8, alignItems: "center", justifyContent: "center", flexDirection: "row", gap: 5 },
  switchOn: { backgroundColor: UI.raised },
  switchText: { fontSize: 12.5, fontFamily: fonts.regular },
  liveDot: { width: 6, height: 6, borderRadius: 3, backgroundColor: UI.good },
  sessionCaption: { color: UI.textFaint, fontSize: 11, fontFamily: fonts.regular, paddingHorizontal: 4 },
  note: { color: UI.textDim, fontSize: 13, lineHeight: 19, paddingHorizontal: 4, paddingVertical: 4, fontFamily: fonts.regular },
  more: { flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 6, minHeight: 44, borderRadius: 10 },
  moreText: { color: UI.textDim, fontSize: 12, fontFamily: fonts.regular },
}));
