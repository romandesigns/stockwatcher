import { parseTradeCheck, serverUrl, type TradeCheck } from "@stockwatcher/shared";
import { useEffect, useState } from "react";
import { getToken } from "./token.ts";

/** Whether `symbol` can be traded now on that market, asked once when the card opens; null until known. */
export function useTradeCheck(symbol: string, source: "live" | "replay", off = false): TradeCheck | null {
  const [check, setCheck] = useState<TradeCheck | null>(null);
  useEffect(() => {
    if (off) return;
    const stop = new AbortController();
    const token = getToken();
    fetch(serverUrl(`/api/trade-check?source=${source}&symbol=${encodeURIComponent(symbol)}`), { signal: stop.signal, headers: token ? { Authorization: `Bearer ${token}` } : {} })
      .then((r) => (r.ok ? r.json() : null))
      .then((b: unknown) => setCheck(parseTradeCheck(b)))
      // Not known is not an answer: the card shows the plan without it.
      .catch(() => {});
    return () => stop.abort();
  }, [symbol, source, off]);
  return check;
}
