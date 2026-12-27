// The Opportunities list while its panel is mounted: subscribing opts the connection in to
// opportunities.* frames, the last unsubscribe opts it out (usePrewatch's pattern).
import { EMPTY_OPPORTUNITIES, type OpportunitiesChannel, type OpportunitiesState } from "@stockwatcher/shared";
import { useCallback, useSyncExternalStore } from "react";

const NOOP = () => {};

export function useOpportunities(channel: OpportunitiesChannel | undefined): OpportunitiesState {
  const subscribe = useCallback((cb: () => void) => (channel ? channel.subscribe(cb) : NOOP), [channel]);
  const get = useCallback(() => (channel ? channel.get() : EMPTY_OPPORTUNITIES), [channel]);
  return useSyncExternalStore(subscribe, get, get);
}
