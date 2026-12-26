import { EMPTY_SEARCH_STATE, type QuoteSearchChannel, type QuoteSearchHandle } from "@stockwatcher/shared";
import { useMemo, useSyncExternalStore } from "react";

/** One symbol's last price on this page's market, live: a search pinned to it (the web never opens the whole board). */
export function useLivePrice(search: QuoteSearchChannel | undefined, symbol: string): { price: number | null; now: number | null } {
  // The search is open exactly while the card listens.
  const store = useMemo(() => {
    const held: { handle: QuoteSearchHandle | null } = { handle: null };
    return {
      get: () => held.handle?.get() ?? EMPTY_SEARCH_STATE,
      subscribe: (fn: () => void) => {
        if (!search) return () => {};
        const h = search.open("opportunity", { filters: [], sort: "activity", limit: 1, pins: [symbol] });
        held.handle = h;
        const off = h.subscribe(fn);
        return () => {
          off();
          h.close();
          held.handle = null;
        };
      },
    };
  }, [search, symbol]);
  const s = useSyncExternalStore(store.subscribe, store.get);
  const p = s.rows.get(symbol)?.price;
  return { price: p !== undefined && p > 0 ? p : null, now: s.t };
}
