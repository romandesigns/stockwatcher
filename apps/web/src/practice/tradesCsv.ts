import { formatEtDateKey, formatEtTime, tradingDayOf, type PaperTrade } from "@stockwatcher/chart-core";

const HEADS = ["Date", "Opened (ET)", "Closed (ET)", "Stock", "Side", "Shares", "Entry", "Exit", "Fee", "Result"];

/** The past trades as a spreadsheet, oldest first. Plain numbers, so the sheet can add them up. */
export function tradesCsv(trades: readonly PaperTrade[]): string {
  const rows = trades.toReversed().map((t) => [formatEtDateKey(tradingDayOf(t.closedAt)), formatEtTime(t.openedAt), formatEtTime(t.closedAt), t.symbol, t.side === "buy" ? "Long" : "Short", t.qty, +t.entry.toFixed(4), +t.exit.toFixed(4), (t.fee ?? 0).toFixed(2), t.result.toFixed(2)]);
  return [HEADS, ...rows].map((r) => r.join(",")).join("\r\n") + "\r\n";
}

/** Hands `text` to the browser as a file. */
export function saveFile(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/csv;charset=utf-8" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
