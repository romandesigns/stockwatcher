import { parsePaperTrades, type PaperTrades } from "@stockwatcher/chart-core";
import { serverUrl } from "@stockwatcher/shared";
import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { getToken } from "./token.ts";
import type { ChartFeed } from "./types.ts";

/** How long after a failed read it is tried again. */
const RETRY_MS = 5000;

export interface PastTrades {
  /** Null until the list has been read (or when the server keeps none). */
  data: PaperTrades | null;
  /** Whether it is known if there are any, so the layout does not open a panel late. */
  ready: boolean;
}

/**
 * The market's past practice trades (crates/server/src/trade_log.rs): read once, and again whenever
 * the server's `paper.state` names a newer one (`lastTradeId`), so nothing is polled and a
 * reconnect catches up by itself.
 */
export function usePaperTrades(feed: Pick<ChartFeed, "paper">, source: "live" | "replay"): PastTrades {
  const paper = feed.paper;
  const subscribe = useCallback((cb: () => void) => (paper ? paper.subscribe(cb) : () => {}), [paper]);
  // null: no state yet; -1: a server without the log. A number, so only a new trade re-renders.
  const lastId = useSyncExternalStore(
    subscribe,
    useCallback(() => {
      const s = paper?.latest();
      return s ? (s.lastTradeId ?? -1) : null;
    }, [paper]),
  );
  const [data, setData] = useState<PaperTrades | null>(null);
  const [failures, setFailures] = useState(0);
  const need = lastId !== null && lastId > 0 && data?.lastId !== lastId;
  useEffect(() => {
    if (!need) return;
    let live = true;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const token = getToken();
    void fetch(serverUrl(`/api/paper/trades?source=${source}`), { headers: token ? { Authorization: `Bearer ${token}` } : {} })
      .then((res) => (res.ok ? res.json() : null))
      .catch(() => null)
      .then((body: unknown) => {
        if (!live) return;
        const parsed = parsePaperTrades(body);
        if (parsed) setData(parsed);
        else retry = setTimeout(() => setFailures((n) => n + 1), RETRY_MS);
      });
    return () => {
      live = false;
      clearTimeout(retry);
    };
  }, [need, lastId, source, failures]);
  const ready = !paper || (lastId !== null && (lastId <= 0 || data !== null));
  return useMemo(() => ({ data, ready }), [data, ready]);
}
