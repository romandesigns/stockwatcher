// The AI panel while its panel is mounted: subscribing opts the connection in to ai.* frames,
// the last unsubscribe opts it out (useHod's pattern).
import { EMPTY_AI, type AiChannel, type AiState } from "@stockwatcher/shared";
import { useCallback, useSyncExternalStore } from "react";

const NOOP = () => {};

export function useAi(channel: AiChannel | undefined): AiState {
  const subscribe = useCallback((cb: () => void) => (channel ? channel.subscribe(cb) : NOOP), [channel]);
  const get = useCallback(() => (channel ? channel.get() : EMPTY_AI), [channel]);
  return useSyncExternalStore(subscribe, get, get);
}
