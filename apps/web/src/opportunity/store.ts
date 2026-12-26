// Which alert the opportunity card is open for. A module store like lib/toastStore.ts: the rows
// that open it (Runners, the notification log) are memoized leaves far from the page that holds
// the account, and one card is open at a time.
import type { OpportunityAlert } from "@stockwatcher/shared";

let current: OpportunityAlert | null = null;
const listeners = new Set<() => void>();

export const getOpportunity = (): OpportunityAlert | null => current;
export function openOpportunity(a: OpportunityAlert | null): void {
  current = a;
  for (const l of listeners) l();
}
export function subscribeOpportunity(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}
