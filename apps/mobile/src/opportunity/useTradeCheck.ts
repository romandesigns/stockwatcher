import { authenticatedFetch, parseTradeCheck, type TradeCheck } from "@stockwatcher/shared";
import { useEffect, useState } from "react";

import { SERVER_URL } from "../feed/server";
import { getAccessToken } from "../storage/secure";

/** Whether `symbol` can be traded now on that market, asked once when the sheet opens; null until known. */
export function useTradeCheck(symbol: string, source: "live" | "replay", off = false): TradeCheck | null {
  const [check, setCheck] = useState<TradeCheck | null>(null);
  useEffect(() => {
    if (off) return;
    let on = true;
    getAccessToken()
      .catch(() => null)
      .then((t) => authenticatedFetch(`${SERVER_URL}/api/trade-check?source=${source}&symbol=${encodeURIComponent(symbol)}`, t))
      .then((r) => (r.ok ? r.json() : null))
      .then((b: unknown) => on && setCheck(parseTradeCheck(b)))
      // Not known is not an answer: the sheet shows the plan without it.
      .catch(() => {});
    return () => {
      on = false;
    };
  }, [symbol, source, off]);
  return check;
}
