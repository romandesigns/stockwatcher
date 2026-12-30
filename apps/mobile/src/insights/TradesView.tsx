import { money } from "@stockwatcher/app-state";
import { formatPrice } from "@stockwatcher/chart-core";
import { playHaptic, Sheet, themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { alertLine, nextToReview, REVIEW_HABITS, REVIEW_SETUPS, reviewDay, reviewHeadline, ruleScore, tradeFacts, tradeLadder, typedPrice, winHeadline, type ReviewAcct, type ReviewRow, type ReviewRule, type ReviewTrade, type TradeNotes, type TradeReviewView } from "@stockwatcher/shared";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Keyboard, Pressable, ScrollView, StyleSheet, Text, TextInput, View, type ScrollViewInstance } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { useReducedMotion } from "../motion/useReducedMotion";
import { Choice, SheetButton, tone } from "../practice/parts";
import { Curve, Plot, Title } from "../practice/PerformanceSheet";
import { fonts, keyboardAppearance } from "../theme";
import { showToast } from "../ui/toast";
import { review, useTradeReview, useTyped } from "./tradeReview";

// Insights › My trades on the phone (the web's apps/web/src/insights/TradesView.tsx): the same
// trades, reviews, results and checklist, a trade's review in a sheet. Reports are added on the web
// or the desktop, where the file is. The server works out every number.

const ACCTS = [
  ["real", "Real"],
  ["practice", "Practice"],
] as const;
type Page = "trades" | "results" | "checklist";
const PAGES = [
  ["trades", "Trades"],
  ["results", "Results"],
  ["checklist", "Checklist"],
] as const;
/** From this content width parts sit side by side (the Fold unfolded, a phone on its side). */
const TWO_UP = 560;
const GAP = 28;

export function TradesView() {
  useThemeVersion();
  const insets = useSafeAreaInsets();
  const { acct, view, error, unsaved } = useTradeReview();
  const [page, setPage] = useState<Page>("trades");
  const [width, setWidth] = useState(0);
  const two = width >= TWO_UP;
  return (
    <ScrollView
      style={{ flex: 1 }}
      showsVerticalScrollIndicator={false}
      showsHorizontalScrollIndicator={false}
      keyboardShouldPersistTaps="handled"
      keyboardDismissMode="on-drag"
      contentContainerStyle={{ gap: 20, paddingHorizontal: 6, paddingBottom: insets.bottom + 24 }}
      onLayout={(e) => setWidth(e.nativeEvent.layout.width - 12)}
    >
      <View style={two ? s.switchesWide : { gap: 8 }}>
        <Choice label="Account" value={acct} options={ACCTS} onPick={(a: ReviewAcct) => review.setAcct(a)} fill={!two} surface={UI.panel} />
        <Choice label="Show" value={page} options={PAGES} onPick={setPage} fill={!two} surface={UI.panel} />
      </View>
      {(unsaved || (error && view)) && (
        <View accessibilityRole="alert" style={s.notice}>
          <Text style={[s.body, { flex: 1, color: UI.warning }]}>{unsaved ? `Not saved: ${unsaved}` : error}</Text>
          <SmallButton label="Try again" onPress={() => (unsaved ? review.retry() : void review.load())} />
        </View>
      )}
      {width === 0 ? null : view ? (
        <Body view={view} page={page} width={width} />
      ) : error ? (
        <Blank heading="Your trades couldn't be loaded" text={error}>
          <SheetButton label="Try again" onPress={() => void review.load()} style={s.alone} />
        </Blank>
      ) : (
        <Text style={s.dim}>Loading your trades…</Text>
      )}
    </ScrollView>
  );
}

function Body({ view, page, width }: { view: TradeReviewView; page: Page; width: number }) {
  if (page === "checklist") return <Checklist view={view} width={width} />;
  if (view.trades.length === 0) {
    return view.acct === "real" ? <Blank heading="See what your own trades teach you" text="Add your Robinhood report in StockWatcher on your computer. Your trades then show up here by themselves." /> : <Blank heading="No practice trades yet" text="Trades you finish in practice land here by themselves." />;
  }
  return page === "results" ? <Results view={view} width={width} /> : <Trades key={view.acct} view={view} width={width} />;
}

function Blank({ heading, text, children }: { heading: string; text: string; children?: ReactNode }) {
  useThemeVersion();
  return (
    <View style={s.blank}>
      <Text accessibilityRole="header" style={[s.headline, { textAlign: "center" }]}>
        {heading}
      </Text>
      <Text style={[s.dim, { textAlign: "center" }]}>{text}</Text>
      {children}
    </View>
  );
}

// ---------------------------------------------------------------------------------------- the trades

const FILTERS = [
  ["all", "All"],
  ["todo", "To review"],
  ["won", "Won"],
  ["lost", "Lost"],
] as const;
type Filter = (typeof FILTERS)[number][0];
const passes = (t: ReviewTrade, f: Filter) => f === "all" || (f === "todo" ? !t.review.done : f === "won" ? t.result > 0 : t.result < 0);
const PAGE_ROWS = 40;

function Trades({ view, width }: { view: TradeReviewView; width: number }) {
  useThemeVersion();
  const reducedMotion = useReducedMotion();
  const [filter, setFilter] = useState<Filter>("all");
  const [find, setFind] = useState("");
  const [shown, setShown] = useState(PAGE_ROWS);
  const [open, setOpen] = useState<string | null>(null);
  const { trades } = view;
  const picked = trades.find((t) => t.id === open);
  const list = trades.filter((t) => passes(t, filter) && t.symbol.includes(find.trim().toUpperCase()));
  const most = trades.reduce((m, t) => Math.max(m, Math.abs(t.result)), 0.01);
  const curve = [{ label: "Start", value: 0 }, ...trades.map((t) => ({ label: `${t.symbol}, ${reviewDay(t.endDay)}`, value: t.running })).reverse()];
  const two = width >= TWO_UP;
  const done = (t: ReviewTrade) => {
    playHaptic("selection");
    const next = nextToReview(trades, t.id);
    review.review(t.id, { done: true });
    setOpen(next);
    if (next === null) showToast("All reviewed");
  };
  return (
    <>
      <Headline>{reviewHeadline(view.stats)}</Headline>
      <Plot name="Running result" bars={curve} read={(b) => `${b.label} · ${money(b.value)}`} edges width={width}>
        {(at, w) => <Curve bars={curve} at={at} width={w} height={two ? 190 : 150} />}
      </Plot>
      <View style={{ gap: 10 }}>
        <View style={two ? s.switchesWide : { gap: 8 }}>
          <Choice label="Trades shown" value={filter} options={FILTERS} onPick={setFilter} fill={!two} surface={UI.panel} />
          <TextInput keyboardAppearance={keyboardAppearance()} accessibilityLabel="Find a stock" placeholder="Find a stock" placeholderTextColor={UI.textFaint} value={find} onChangeText={setFind} autoCapitalize="characters" autoCorrect={false} returnKeyType="search" selectionColor={UI.accent} style={[s.input, two && { flex: 1 }]} />
        </View>
        <View>
          {list.slice(0, shown).map((t) => (
            <Pressable
              key={t.id}
              accessibilityRole="button"
              accessibilityLabel={`${t.symbol}, ${reviewDay(t.endDay)}, ${money(t.result)}${t.review.done ? "" : ", to review"}`}
              onPress={() => {
                playHaptic("selection");
                setOpen(t.id);
              }}
              style={({ pressed }) => [s.row, pressed && { backgroundColor: UI.panel }]}
            >
              <View style={{ flex: 2, minWidth: 0 }}>
                <Text numberOfLines={1} style={s.strong}>
                  {t.symbol}
                </Text>
                <Text numberOfLines={1} style={s.small}>
                  {[reviewDay(t.endDay), ...(t.review.setup ? [t.review.setup] : []), ...(t.review.done ? [] : ["to review"])].join(" · ")}
                </Text>
              </View>
              <Bar part={Math.abs(t.result) / most} good={t.result >= 0} />
              <Text style={[s.sum, { color: tone(t.result) }]}>{money(t.result)}</Text>
            </Pressable>
          ))}
        </View>
        {list.length === 0 && <Text style={s.dim}>{filter === "todo" && find === "" ? "Everything is reviewed" : "Nothing matches"}</Text>}
        {list.length > shown && <SheetButton label="Show older trades" onPress={() => setShown(shown + PAGE_ROWS * 2)} style={s.alone} />}
      </View>
      {view.open.length > 0 && (
        <View style={{ gap: 6 }}>
          <Title>Still open</Title>
          {view.open.map((o) => (
            <Text key={`${o.symbol}${o.day}`} style={s.dim}>
              <Text style={s.strong}>{o.symbol}</Text> {+o.qty.toFixed(4)} at {formatPrice(o.entry)}
            </Text>
          ))}
        </View>
      )}
      {view.orphans > 0 && (
        <Text style={s.small}>
          {view.orphans} {view.orphans === 1 ? "sell is" : "sells are"} left out because the buy isn't in your reports. Adding a longer report usually fixes it.
        </Text>
      )}
      <Sheet open={picked !== undefined} onClose={() => setOpen(null)} title="" reducedMotion={reducedMotion} tall>
        {picked && <Review key={picked.id} trade={picked} rules={view.rules} more={nextToReview(trades, picked.id) !== null} onDone={() => done(picked)} />}
      </Sheet>
    </>
  );
}

function Bar({ part, good }: { part: number; good: boolean }) {
  return (
    <View style={{ flex: 1 }}>
      <View style={{ height: 8, borderRadius: 3, width: `${Math.max(3, part * 100)}%`, backgroundColor: good ? UI.good : UI.critical }} />
    </View>
  );
}
function Headline({ children }: { children: string }) {
  useThemeVersion();
  return (
    <Text accessibilityRole="header" style={s.headline}>
      {children}
    </Text>
  );
}

// ------------------------------------------------------------------------------------- one trade's review

/** How much of the sheet the keyboard covers: a sheet is its own window, which the system does not resize. */
function useKeyboardHeight(): number {
  const [height, setHeight] = useState(0);
  useEffect(() => {
    const show = Keyboard.addListener("keyboardDidShow", (e) => setHeight(e.endCoordinates.height));
    const hide = Keyboard.addListener("keyboardDidHide", () => setHeight(0));
    return () => {
      show.remove();
      hide.remove();
    };
  }, []);
  return height;
}

function Review({ trade: t, rules, more, onDone }: { trade: ReviewTrade; rules: readonly ReviewRule[]; more: boolean; onDone: () => void }) {
  useThemeVersion();
  const r = t.review;
  const save = (change: Partial<TradeNotes>) => review.review(t.id, change);
  const lesson = useTyped(r.lesson ?? "", (text) => save({ lesson: text.trim() || undefined }));
  const scroll = useRef<ScrollViewInstance>(null);
  const keyboard = useKeyboardHeight();
  const [writing, setWriting] = useState(false);
  // The lesson is the last field: with the keyboard up, the end of the sheet is where it is.
  useEffect(() => {
    if (writing && keyboard > 0) scroll.current?.scrollToEnd({ animated: true });
  }, [writing, keyboard]);
  const alert = alertLine(t);
  const asked = rules.filter((x) => x.on);
  // A setup he no longer picks from still shows on the trades that have it.
  const setups = r.setup && !(REVIEW_SETUPS as readonly string[]).includes(r.setup) ? [...REVIEW_SETUPS, r.setup] : REVIEW_SETUPS;
  return (
    <ScrollView ref={scroll} style={{ flex: 1 }} showsVerticalScrollIndicator={false} showsHorizontalScrollIndicator={false} keyboardShouldPersistTaps="handled" contentContainerStyle={{ gap: 24, paddingBottom: 8 + keyboard }}>
      <View style={{ gap: 4 }}>
        <View style={{ flexDirection: "row", alignItems: "baseline", gap: 12 }}>
          <Text accessibilityRole="header" numberOfLines={1} style={[s.headline, { flexShrink: 1 }]}>
            {t.symbol}
          </Text>
          <Text style={[s.headline, { color: tone(t.result), fontVariant: ["tabular-nums"] }]}>{money(t.result)}</Text>
        </View>
        <Text style={s.small}>{tradeFacts(t)}</Text>
      </View>
      <Ladder trade={t} />
      {alert && <Text style={[s.small, { marginTop: -8 }]}>{alert}</Text>}
      <Ask heading="What was the setup?">
        <View style={s.chips}>
          {setups.map((x) => (
            <Chip key={x} label={x} on={r.setup === x} onPick={() => save({ setup: r.setup === x ? undefined : x })} />
          ))}
        </View>
      </Ask>
      <Ask heading="What did you plan?">
        <View style={{ flexDirection: "row", gap: 12 }}>
          <Price label="Stop" value={r.stop} onSave={(stop) => save({ stop })} />
          <Price label="Target" value={r.target} onSave={(target) => save({ target })} />
        </View>
      </Ask>
      {asked.length > 0 && (
        <Ask heading="Before you bought, was this true?">
          {asked.map((rule) => (
            <View key={rule.id} style={s.check}>
              <Text style={[s.body, { flex: 1 }]}>{rule.text}</Text>
              {([true, false] as const).map((v) => (
                <Chip key={String(v)} label={v ? "Yes" : "No"} a11y={`${rule.text}: ${v ? "yes" : "no"}`} on={r.checks[rule.id] === v} onPick={() => save({ checks: without(r.checks, rule.id, v) })} />
              ))}
            </View>
          ))}
        </Ask>
      )}
      <Ask heading="How did you handle it?">
        <View style={s.chips}>
          {REVIEW_HABITS.map((h) => {
            const on = r.habits.includes(h);
            return <Chip key={h} label={h} on={on} onPick={() => save({ habits: on ? r.habits.filter((x) => x !== h) : [...r.habits, h] })} />;
          })}
        </View>
      </Ask>
      <Ask heading="What did it teach you?">
        <TextInput
          keyboardAppearance={keyboardAppearance()}
          accessibilityLabel="What it taught you"
          placeholder="One sentence is enough"
          placeholderTextColor={UI.textFaint}
          multiline
          maxLength={500}
          value={lesson.value}
          onChangeText={lesson.onChangeText}
          onFocus={() => setWriting(true)}
          onBlur={() => {
            setWriting(false);
            lesson.onBlur();
          }}
          selectionColor={UI.accent}
          style={[s.field, s.lesson]}
        />
      </Ask>
      <View style={{ flexDirection: "row" }}>{r.done ? <SheetButton label="Mark as not reviewed" onPress={() => save({ done: false })} /> : <SheetButton primary label={more ? "Done, next trade" : "Done"} onPress={onDone} />}</View>
    </ScrollView>
  );
}

/** Answering a rule the same way twice takes the answer back. */
function without(checks: Readonly<Record<string, boolean>>, id: string, v: boolean): Record<string, boolean> {
  const { [id]: was, ...rest } = checks;
  return was === v ? rest : { ...rest, [id]: v };
}

const Ask = ({ heading, children }: { heading: string; children: ReactNode }) => (
  <View style={{ gap: 10 }}>
    <Title>{heading}</Title>
    {children}
  </View>
);

function Chip({ label, a11y, on, onPick }: { label: string; a11y?: string; on: boolean; onPick: () => void }) {
  useThemeVersion();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={a11y ?? label}
      accessibilityState={{ selected: on }}
      onPress={() => {
        playHaptic("selection");
        onPick();
      }}
      style={({ pressed }) => [s.chip, on && { backgroundColor: UI.text }, pressed && { opacity: 0.8 }]}
    >
      <Text style={[s.chipText, on && { color: UI.panel }]}>{label}</Text>
    </Pressable>
  );
}

function Price({ label, value, onSave }: { label: string; value: number | undefined; onSave: (v: number | undefined) => void }) {
  useThemeVersion();
  const typed = useTyped(value === undefined ? "" : String(value), (text) => {
    const p = typedPrice(text);
    if (p !== null) onSave(p);
  });
  const bad = typedPrice(typed.value) === null;
  return (
    <View style={{ flex: 1, minWidth: 0, gap: 4 }}>
      <Text style={s.small}>{label}</Text>
      <TextInput keyboardAppearance={keyboardAppearance()} accessibilityLabel={`${label}, dollars`} keyboardType="decimal-pad" returnKeyType="done" selectTextOnFocus selectionColor={UI.accent} value={typed.value} onChangeText={typed.onChangeText} onBlur={() => typed.onBlur(bad)} style={s.field} />
      {bad && (
        <Text accessibilityRole="alert" style={[s.small, { color: UI.warning }]}>
          Enter a price, like 2.15
        </Text>
      )}
    </View>
  );
}

/** Entry, exit, stop and target on one rail: how far it went, against the plan. */
function Ladder({ trade: t }: { trade: ReviewTrade }) {
  useThemeVersion();
  const marks = tradeLadder(t);
  const [a, b] = [marks[0]!.at, marks[1]!.at];
  return (
    <View accessible accessibilityRole="image" accessibilityLabel={marks.map((m) => `${m.label} ${formatPrice(m.price)}`).join(", ")} style={{ height: 104 }}>
      <View style={[s.rail, { left: 0, right: 0, borderRadius: 3, backgroundColor: UI.raised }]} />
      <View style={[s.rail, { left: `${Math.min(a, b) * 100}%`, width: `${Math.abs(a - b) * 100}%`, backgroundColor: t.result < 0 ? UI.critical : UI.good }]} />
      {marks.map((m) => {
        const plan = m.label === "Stop" || m.label === "Target";
        const pin = plan ? 16 : 24;
        return (
          // A box centred on the mark, wide enough for its words.
          <View key={m.label} style={[s.mark, { left: `${m.at * 100}%` }]}>
            <View style={{ position: "absolute", top: 52 - pin / 2, width: 4, height: pin, borderRadius: 2, backgroundColor: plan ? UI.textDim : UI.text }} />
            {m.row && (
              <View style={[{ position: "absolute", alignItems: "center" }, m.row === "above" ? { bottom: 68 } : { top: 68 }]}>
                <Text style={[s.strong, s.tab, plan && { color: UI.textDim }]}>{formatPrice(m.price)}</Text>
                <Text style={s.small}>{m.label}</Text>
              </View>
            )}
          </View>
        );
      })}
    </View>
  );
}

// --------------------------------------------------------------------------------------- the results

function Results({ view, width }: { view: TradeReviewView; width: number }) {
  useThemeVersion();
  const st = view.stats;
  const most = Math.max(st.averageWin, st.averageLoss, 0.01);
  const ahead = st.need === undefined || st.rate >= st.need;
  const two = width >= TWO_UP;
  const col = two ? (width - GAP) / 2 : width;
  const noted = view.trades.some((t) => t.review.setup || t.review.habits.length > 0);
  // Two columns on a wide screen, each group under the shorter one, so they end close together.
  const columns: { rows: number; groups: TradeReviewView["groups"] }[] = Array.from({ length: two ? 2 : 1 }, () => ({ rows: 0, groups: [] }));
  for (const g of view.groups) {
    const to = columns.reduce((x, y) => (y.rows < x.rows ? y : x));
    to.groups.push(g);
    to.rows += g.rows.length + 1;
  }
  return (
    <>
      <View style={{ gap: 6 }}>
        <Headline>{winHeadline(st)}</Headline>
        {st.trades < view.enough && (
          <Text style={s.dim}>
            Only {st.trades} {st.trades === 1 ? "trade" : "trades"} so far. Treat all of this as a hint until you have about {view.enough}.
          </Text>
        )}
      </View>
      <View style={s.wrap}>
        <View style={{ width: col, gap: 10 }}>
          <Title>How often you win</Title>
          <View accessible accessibilityRole="image" accessibilityLabel={`You win ${Math.round(st.rate * 100)}%${st.need === undefined ? "" : `, and break even at ${Math.round(st.need * 100)}%`}`} style={{ height: 20, justifyContent: "center" }}>
            <View style={{ height: 12, borderRadius: 6, overflow: "hidden", backgroundColor: UI.raised }}>
              <View style={{ height: 12, width: `${st.rate * 100}%`, backgroundColor: ahead ? UI.good : UI.critical }} />
            </View>
            {st.need !== undefined && <View style={{ position: "absolute", top: 0, bottom: 0, left: `${st.need * 100}%`, width: 2, marginLeft: -1, borderRadius: 1, backgroundColor: UI.text }} />}
          </View>
          <View style={s.ends}>
            <Text style={s.small}>
              {st.wins} of {st.trades} won
            </Text>
            {st.need !== undefined && <Text style={s.small}>Break even at {Math.round(st.need * 100)}%</Text>}
          </View>
        </View>
        <View style={{ width: col, gap: 10 }}>
          <Title>Average win and loss</Title>
          {(
            [
              ["Win", st.averageWin, UI.good],
              ["Loss", st.averageLoss, UI.critical],
            ] as const
          ).map(([name, v, color]) => (
            <View key={name} style={s.compare}>
              <Text style={[s.small, { width: 32 }]}>{name}</Text>
              <View style={{ flex: 1 }}>
                <View style={{ height: 12, borderRadius: 3, width: `${(v / most) * 100}%`, backgroundColor: color }} />
              </View>
              <Text style={[s.strong, s.tab]}>${v.toFixed(2)}</Text>
            </View>
          ))}
        </View>
        <View style={{ width: col, gap: 2 }}>
          <Title>Average trade</Title>
          <Text style={[s.big, { color: tone(st.average) }]}>{money(st.average)}</Text>
        </View>
      </View>
      {!noted && <Text style={s.dim}>Review a few trades and this page also compares your setups and habits.</Text>}
      <View style={{ flexDirection: "row", gap: GAP }}>
        {columns.map((c, i) => (
          <View key={i} style={{ flex: 1, minWidth: 0, gap: 24 }}>
            {c.groups.map((g) => (
              <Group key={g.name} name={g.name} rows={g.rows} />
            ))}
          </View>
        ))}
      </View>
      {view.groups.some((g) => g.rows.some((r) => r.few)) && <Text style={s.small}>Faded rows have too few trades to judge.</Text>}
    </>
  );
}

function Group({ name, rows }: { name: string; rows: readonly ReviewRow[] }) {
  useThemeVersion();
  const most = rows.reduce((m, r) => Math.max(m, Math.abs(r.total)), 0.01);
  return (
    <View style={{ gap: 10 }}>
      <Title>{name}</Title>
      {rows.map((r) => (
        <View key={r.name} accessible style={[s.compare, r.few && { opacity: 0.6 }]}>
          <View style={{ flex: 1.4, minWidth: 0 }}>
            <Text numberOfLines={1} style={s.body}>
              {r.name}
            </Text>
            <Text style={s.small}>
              {r.wins} of {r.trades} won
            </Text>
          </View>
          <Bar part={Math.abs(r.total) / most} good={r.total >= 0} />
          <Text style={[s.sum, { color: tone(r.total) }]}>{money(r.total)}</Text>
        </View>
      ))}
    </View>
  );
}

// ------------------------------------------------------------------------------------- the checklist

function Checklist({ view, width }: { view: TradeReviewView; width: number }) {
  useThemeVersion();
  const [text, setText] = useState("");
  const [on, off] = [view.rules.filter((r) => r.on), view.rules.filter((r) => !r.on)];
  const lessons = view.trades.filter((t) => t.review.lesson).slice(0, 40);
  const add = async (rule: string) => {
    if (!rule.trim() || !(await review.addRule(rule.trim()))) return false;
    showToast("Added to your checklist");
    return true;
  };
  const submit = async () => {
    // Kept when it could not be saved.
    if (!(await add(text))) return;
    setText("");
    Keyboard.dismiss();
  };
  const put = async (r: ReviewRule, to: boolean) => {
    if (await review.setRule(r.id, to)) showToast(to ? "Back on your checklist" : "Removed from your checklist", { action: { label: "Undo", run: () => void review.setRule(r.id, !to) } });
  };
  const col = width >= TWO_UP ? (width - GAP) / 2 : width;
  return (
    <>
      <View style={{ gap: 6 }}>
        <Headline>Your checklist for the next trade</Headline>
        <Text style={s.dim}>Each rule is asked when you review a trade, so you see whether it earns its place.</Text>
      </View>
      <View style={s.wrap}>
        <View style={{ width: col, gap: 14 }}>
          {on.map((r) => (
            <Line key={r.id} text={r.text} sub={ruleScore(r)} action="Remove" onPress={() => void put(r, false)} />
          ))}
          <View style={{ flexDirection: "row", gap: 8 }}>
            <TextInput keyboardAppearance={keyboardAppearance()} accessibilityLabel="A new rule" placeholder="Add a rule" placeholderTextColor={UI.textFaint} maxLength={140} value={text} onChangeText={setText} onSubmitEditing={() => void submit()} returnKeyType="done" selectionColor={UI.accent} style={[s.input, { flex: 1 }]} />
            <SheetButton primary label="Add" disabled={!text.trim()} onPress={() => void submit()} style={s.add} />
          </View>
          {off.length > 0 && <Title>Set aside</Title>}
          {off.map((r) => (
            <Line key={r.id} text={r.text} sub={ruleScore(r)} action="Put back" onPress={() => void put(r, true)} />
          ))}
        </View>
        <View style={{ width: col, gap: 14 }}>
          <Title>What your trades taught you</Title>
          {lessons.length === 0 && <Text style={s.dim}>The lessons you write in your reviews collect here.</Text>}
          {lessons.map((t) => {
            const known = view.rules.some((r) => r.on && r.text === t.review.lesson);
            return <Line key={t.id} text={t.review.lesson!} sub={`${t.symbol}, ${reviewDay(t.endDay)}, ${money(t.result)}`} action={known ? "On your checklist" : "Make it a rule"} disabled={known} onPress={() => void add(t.review.lesson!)} />;
          })}
        </View>
      </View>
    </>
  );
}

function Line({ text, sub, action, disabled, onPress }: { text: string; sub: string; action: string; disabled?: boolean; onPress: () => void }) {
  useThemeVersion();
  return (
    <View style={s.line}>
      <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
        <Text style={s.body}>{text}</Text>
        {sub.split(" · ").map((part) => (
          <Text key={part} style={s.small}>
            {part}
          </Text>
        ))}
      </View>
      <SmallButton label={action} a11y={`${action}: ${text}`} disabled={disabled} onPress={onPress} />
    </View>
  );
}

function SmallButton({ label, a11y, disabled, onPress }: { label: string; a11y?: string; disabled?: boolean; onPress: () => void }) {
  useThemeVersion();
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={a11y ?? label} accessibilityState={{ disabled: !!disabled }} disabled={disabled} onPress={onPress} style={({ pressed }) => [s.quietButton, pressed && { backgroundColor: UI.row }]}>
      <Text style={[s.small, { fontFamily: fonts.semibold }, disabled && { opacity: 0.6 }]}>{label}</Text>
    </Pressable>
  );
}

const s = themed(() => StyleSheet.create({
  switchesWide: { flexDirection: "row", alignItems: "center", gap: 10 },
  notice: { flexDirection: "row", alignItems: "center", gap: 8, minHeight: 48, paddingLeft: 12, borderRadius: 12, backgroundColor: UI.panel },
  blank: { alignItems: "center", alignSelf: "center", maxWidth: 340, gap: 12, paddingVertical: 72 },
  headline: { color: UI.text, fontSize: 21, lineHeight: 27, fontFamily: fonts.semibold, letterSpacing: -0.4 },
  big: { fontSize: 32, lineHeight: 40, fontFamily: fonts.semibold, letterSpacing: -0.8, fontVariant: ["tabular-nums"] },
  body: { color: UI.text, fontSize: 14, lineHeight: 19, fontFamily: fonts.regular },
  dim: { color: UI.textDim, fontSize: 14, lineHeight: 20, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  small: { color: UI.textDim, fontSize: 13, lineHeight: 18, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  strong: { color: UI.text, fontSize: 14, lineHeight: 19, fontFamily: fonts.semibold },
  tab: { fontVariant: ["tabular-nums"] },
  sum: { minWidth: 76, textAlign: "right", fontSize: 14, fontFamily: fonts.semibold, fontVariant: ["tabular-nums"] },
  row: { minHeight: 52, flexDirection: "row", alignItems: "center", gap: 12, paddingHorizontal: 8, marginHorizontal: -8, borderRadius: 10 },
  compare: { flexDirection: "row", alignItems: "center", gap: 12 },
  ends: { flexDirection: "row", flexWrap: "wrap", justifyContent: "space-between", columnGap: 12 },
  wrap: { flexDirection: "row", flexWrap: "wrap", gap: GAP },
  // On the page a field is the panel colour; in the sheet, which is the panel, a step up.
  input: { minHeight: 44, paddingHorizontal: 12, borderRadius: 12, backgroundColor: UI.panel, color: UI.text, fontSize: 15, fontFamily: fonts.regular },
  field: { minHeight: 48, paddingHorizontal: 12, borderRadius: 12, backgroundColor: UI.row, color: UI.text, fontSize: 16, fontFamily: fonts.regular, fontVariant: ["tabular-nums"] },
  lesson: { minHeight: 88, paddingVertical: 12, textAlignVertical: "top" },
  chips: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
  chip: { minHeight: 44, justifyContent: "center", paddingHorizontal: 14, borderRadius: 12, backgroundColor: UI.row },
  chipText: { color: UI.textDim, fontSize: 14, fontFamily: fonts.semibold },
  check: { flexDirection: "row", alignItems: "center", gap: 6 },
  rail: { position: "absolute", top: 49, height: 6 },
  mark: { position: "absolute", top: 0, bottom: 0, width: 80, marginLeft: -40, alignItems: "center" },
  line: { flexDirection: "row", alignItems: "flex-start", gap: 8 },
  quietButton: { minHeight: 44, justifyContent: "center", paddingHorizontal: 10, borderRadius: 10, marginTop: -4 },
  alone: { flexGrow: 0, flexBasis: "auto", alignSelf: "center", paddingHorizontal: 20 },
  add: { flexGrow: 0, flexBasis: "auto", paddingHorizontal: 20, minHeight: 44 },
}));
