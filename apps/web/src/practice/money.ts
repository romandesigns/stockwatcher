import { formatSize } from "@stockwatcher/chart-core";

/** "+$1,240.50", "−$82.00", "$0.00". */
export function money(v: number): string {
  const cents = Math.round(Math.abs(v) * 100);
  const sign = cents === 0 ? "" : v < 0 ? "−" : "+";
  return `${sign}$${formatSize(Math.floor(cents / 100))}.${String(cents % 100).padStart(2, "0")}`;
}
