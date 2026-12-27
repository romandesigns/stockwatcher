// The Opportunities list (owner, 2026-12-26: "a short Opportunities list, separate from the
// alerts"): stocks an alert fired on that can also be traded at a reasonable cost, each with the
// price to wait for, and a pretend trade for every one that reached it (server
// crates/server/src/opportunity; the rule is market-providers dip.rs, `dip-1`). It never rings and
// never says "buy": the rule lost money in its one test, and the record is drawn above the list.
//
// Wire contract: `opportunities.subscribe` -> `opportunities.snapshot`, again on every change.
// Gated on the welcome's `opportunities.v1`.

import type { OpportunityAlert } from "./opportunity.ts";
import { netPct, VERDICT_LABEL, type SetupEvidence, type SetupVerdict } from "./scorecard.ts";
import { spreadPct } from "./spread.ts";

export const OPPORTUNITIES_FEATURE = "opportunities.v1";

export interface WaitingWire {
  symbol: string;
  /** Its last alert, epoch ms. */
  at: number;
  price: number;
  /** The price to wait for. */
  buy: number;
  awayPct: number;
  /** How far it has run since before the alert. */
  upPct: number;
  /** 0 at its high, 1 at the buy price. */
  near: number;
  spreadBp: number;
}

/** `entry`: just touched, still the tested trade. `running`: too late to join. `missed`: nothing traded in time. */
export type TestTradeState = "entry" | "running" | "done" | "missed";

export interface TestTradeWire {
  symbol: string;
  at: number;
  state: TestTradeState;
  buy: number;
  price: number;
  stop: number;
  target: number;
  spreadBp: number;
  /** After the spread, percent; null when it never got in. */
  netPct: number | null;
  how: "target" | "stop" | "time" | null;
}

export interface OpportunitiesSnapshotMessage {
  type: "opportunities.snapshot";
  now: number;
  /** The rule's own limits. */
  rule: { maxSpreadBp: number };
  study: { from: string; to: string; trades: number; wins: number; netPct: number; lowPct: number; highPct: number };
  waiting: WaitingWire[];
  trades: TestTradeWire[];
  today: { trades: number; wins: number; netPct: number | null };
}

export type OpportunitiesClientMessage = { type: "opportunities.subscribe" | "opportunities.unsubscribe" };

export interface OpportunitiesState {
  /** The server lists `opportunities.v1`. */
  available: boolean;
  connected: boolean;
  snapshot: OpportunitiesSnapshotMessage | null;
}

export const EMPTY_OPPORTUNITIES: OpportunitiesState = { available: false, connected: false, snapshot: null };

export interface OpportunitiesChannel {
  get(): OpportunitiesState;
  subscribe(fn: () => void): () => void;
}

/** Subscribed on demand like the Watch card: the first listener opts in, the last opts out. */
export function createOpportunitiesChannel(io: { subscribe(): void; unsubscribe(): void }): OpportunitiesChannel & { apply(m: OpportunitiesSnapshotMessage): void; setConnected(open: boolean): void; setAvailable(on: boolean): void } {
  let state = EMPTY_OPPORTUNITIES;
  const listeners = new Set<() => void>();
  const set = (next: OpportunitiesState) => {
    state = next;
    for (const l of listeners) l();
  };
  return {
    get: () => state,
    subscribe(fn) {
      listeners.add(fn);
      if (listeners.size === 1) io.subscribe();
      return () => {
        if (!listeners.delete(fn) || listeners.size > 0) return;
        io.unsubscribe();
        state = { ...EMPTY_OPPORTUNITIES, available: state.available };
      };
    },
    apply(m) {
      if (Array.isArray(m.waiting) && Array.isArray(m.trades)) set({ ...state, connected: true, snapshot: m });
    },
    setConnected(open) {
      if (!open && state.connected) set({ ...state, connected: false });
    },
    setAvailable(on) {
      if (state.available !== on) set({ ...state, available: on });
    },
  };
}

/** The panel's item count (0 hides it, like every panel). */
export function opportunityItemCount(s: OpportunitiesState): number {
  return s.snapshot ? s.snapshot.waiting.length + s.snapshot.trades.length : 0;
}

const usd = (p: number) => `$${p >= 1 ? p.toFixed(2) : p.toFixed(4)}`;

export interface OpportunityRowView {
  key: string;
  symbol: string;
  /** What to do or what happened, in two or three words. */
  lead: string;
  detail: string;
  tone: "accent" | "good" | "critical" | "muted";
  /** 0–1: how near the buy price is, or where the price stands between stop and target. */
  bar: number;
  /** The card it opens; null when there is nothing left to plan. */
  alert: OpportunityAlert | null;
  aria: string;
}

export interface OpportunitySection {
  id: "entry" | "wait" | "tests";
  title: string;
  rows: OpportunityRowView[];
}

const HOW = { target: "Reached its target", stop: "Hit its stop", time: "30 minutes were up" } as const;

/** The list as both apps draw it: what can be taken now, what to wait for, what the test did. */
export function opportunitySections(m: OpportunitiesSnapshotMessage): OpportunitySection[] {
  const row = (r: Omit<OpportunityRowView, "aria">): OpportunityRowView => ({ ...r, aria: `${r.symbol}, ${r.lead}. ${r.detail}` });
  const kind = "dip-1";
  const trade = (t: TestTradeWire): OpportunityRowView => {
    const key = `${t.symbol}:${t.at}`;
    const bar = Math.min(1, Math.max(0, (t.price - t.stop) / (t.target - t.stop)));
    // The spread can widen between the alert and the dip: the pretend trade pays it, but it is
    // no longer one to point at (BNAI, 2026-12-24: 3.6 % at the dip).
    const costly = t.spreadBp > m.rule.maxSpreadBp;
    if (t.state === "entry") {
      return row({ key, symbol: t.symbol, lead: `At ${usd(t.buy)}`, detail: costly ? `Costly now: spread ${spreadPct(t.spreadBp)}` : `Stop ${usd(t.stop)} · target ${usd(t.target)}`, tone: costly ? "muted" : "accent", bar, alert: { symbol: t.symbol, kind, at: t.at, price: t.buy, spreadBp: t.spreadBp } });
    }
    const result = t.netPct === null ? "No trade" : netPct(t.netPct);
    const detail = t.state === "missed" ? "Nothing traded in time to get in" : t.state === "running" ? "Too late to join" : t.how ? HOW[t.how] : "Ended";
    return row({ key, symbol: t.symbol, lead: result, detail, tone: t.netPct === null || t.state === "running" ? "muted" : t.netPct > 0 ? "good" : "critical", bar, alert: null });
  };
  const sections: OpportunitySection[] = [
    { id: "entry", title: "At the entry", rows: m.trades.filter((t) => t.state === "entry").map(trade) },
    {
      id: "wait",
      title: "Wait for the dip",
      rows: m.waiting.map((w) =>
        row({
          key: w.symbol,
          symbol: w.symbol,
          lead: `Wait for ${usd(w.buy)}`,
          detail: `${usd(w.price)} now, ${Math.max(0, w.awayPct).toFixed(1)}% above · spread ${spreadPct(w.spreadBp)}`,
          tone: "muted",
          bar: w.near,
          alert: { symbol: w.symbol, kind, at: null, price: w.price, spreadBp: w.spreadBp, waitFor: w.buy },
        }),
      ),
    },
    { id: "tests", title: "Test trades", rows: m.trades.filter((t) => t.state !== "entry").map(trade) },
  ];
  return sections.filter((s) => s.rows.length > 0);
}

/** The rule's record, drawn above the list: the scorecard's once it has one, else the study's. */
export function opportunityRecord(m: OpportunitiesSnapshotMessage, e: SetupEvidence | undefined): { verdict: SetupVerdict; label: string; text: string } {
  const verdict: SetupVerdict = e && e.trades > 0 ? e.verdict : m.study.highPct < 0 ? "losing" : "unproven";
  const [net, trades] = e && e.trades > 0 ? [e.net_pct, e.trades] : [m.study.netPct, m.study.trades];
  // Fewer new trades than the study had: the study is still the better answer.
  if (e && e.trades > 0 && e.trades < e.need_trades) {
    return { verdict: m.study.highPct < 0 ? "losing" : verdict, label: VERDICT_LABEL[m.study.highPct < 0 ? "losing" : verdict], text: `${netPct(m.study.netPct)} a trade after costs in ${m.study.trades.toLocaleString("en-US")} tests · ${e.trades} of ${e.need_trades} new ones in` };
  }
  return { verdict, label: VERDICT_LABEL[verdict], text: `${netPct(net)} a trade after costs in ${trades.toLocaleString("en-US")} tests` };
}

/** "Today 3 of 7 made money, −0.40% a trade"; null before the first one ends. */
export function opportunityToday(m: OpportunitiesSnapshotMessage): string | null {
  const t = m.today;
  return t.trades > 0 ? `Today ${t.wins} of ${t.trades} made money, ${netPct(t.netPct)} a trade` : null;
}
