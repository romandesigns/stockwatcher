// One open trade review, for the web and the phone: which account, the view the server last sent,
// and the owner's edits on their way to it. An edit shows at once and is kept until the server has
// it: a failed save says so and stays on screen for `retry`, it never disappears.

import type { ReportRead, ReviewAcct, TradeNotes, TradeReviewApi, TradeReviewView } from "./tradeReview.ts";

export interface TradeReviewState {
  acct: ReviewAcct;
  view: TradeReviewView | null;
  /** Why there is no view, or no newer one. */
  error: string | null;
  /** Why an edit is not saved yet. */
  unsaved: string | null;
}

export interface TradeReviewStore {
  get(): TradeReviewState;
  subscribe(cb: () => void): () => void;
  load(): Promise<void>;
  setAcct(acct: ReviewAcct): void;
  /** The server's version moved (the `tradeReview` settings document). */
  sawRev(rev: number): void;
  review(id: string, change: Partial<TradeNotes>): void;
  retry(): void;
  addRule(text: string): Promise<boolean>;
  setRule(id: string, on: boolean): Promise<boolean>;
  read(text: string): Promise<ReportRead>;
  add(text: string): Promise<ReportRead>;
  undo(ticket: number): Promise<void>;
}

const words = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function createTradeReviewStore(api: TradeReviewApi, acct: ReviewAcct = "real"): TradeReviewStore {
  let state: TradeReviewState = { acct, view: null, error: null, unsaved: null };
  const listeners = new Set<() => void>();
  const set = (next: Partial<TradeReviewState>) => {
    state = { ...state, ...next };
    listeners.forEach((l) => l());
  };
  const edits = new Map<string, { acct: ReviewAcct; id: string; review: TradeNotes }>();
  const withEdits = (view: TradeReviewView): TradeReviewView => {
    const mine = (id: string) => edits.get(`${view.acct}:${id}`)?.review;
    return edits.size === 0 ? view : { ...view, trades: view.trades.map((t) => ({ ...t, review: mine(t.id) ?? t.review })) };
  };

  // Only the newest answer counts: switching accounts mid-request must not show the other one's.
  let asked = 0;
  const load = async () => {
    const mine = ++asked;
    const want = state.acct;
    try {
      const view = await api.view(want);
      if (mine === asked) set({ view: withEdits(view), error: null });
    } catch (e) {
      if (mine === asked) set({ error: words(e) });
    }
  };

  let sending = false;
  const flush = async () => {
    if (sending) return;
    sending = true;
    try {
      for (let next = edits.entries().next(); !next.done; next = edits.entries().next()) {
        const [key, edit] = next.value;
        await api.review(edit.acct, edit.id, edit.review);
        // Edited again while it was on its way: the newer one is sent next.
        if (edits.get(key) === edit) edits.delete(key);
      }
      sending = false;
      set({ unsaved: null });
      await load();
    } catch (e) {
      sending = false;
      set({ unsaved: words(e) });
    }
  };

  const change = async (run: () => Promise<unknown>) => {
    try {
      await run();
    } catch (e) {
      set({ unsaved: words(e) });
      return false;
    }
    set({ unsaved: null });
    await load();
    return true;
  };

  return {
    get: () => state,
    subscribe(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    load,
    setAcct(next) {
      if (next === state.acct) return;
      set({ acct: next, view: null, error: null });
      void load();
    },
    sawRev(rev) {
      // Mid-save the versions are this device's own; the save loads the view when it is done.
      if (state.view && rev > state.view.rev && !sending) void load();
    },
    review(id, change) {
      const trade = state.view?.trades.find((t) => t.id === id);
      if (!state.view || !trade) return;
      edits.set(`${state.view.acct}:${id}`, { acct: state.view.acct, id, review: { ...trade.review, ...change } });
      set({ view: withEdits(state.view) });
      void flush();
    },
    retry: () => void (edits.size > 0 ? flush() : change(async () => {})),
    addRule: (text) => change(() => api.addRule(text)),
    setRule: (id, on) => change(() => api.setRule(id, on)),
    read: (text) => api.importReport(text, false),
    async add(text) {
      const got = await api.importReport(text, true);
      set({ acct: "real", view: state.acct === "real" ? state.view : null });
      await load();
      return got;
    },
    async undo(ticket) {
      await change(() => api.undo(ticket));
    },
  };
}
