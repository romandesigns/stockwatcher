import { createTradeReviewStore, tradeReviewApi } from "@stockwatcher/shared";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { SERVER_URL } from "../feed/server";
import { useApp } from "../state/store";
import { getAccessToken } from "../storage/secure";

/** One for the app's life: leaving the tab never drops an edit that is still being saved. */
export const review = createTradeReviewStore(
  tradeReviewApi(
    (path) => SERVER_URL + path,
    () => getAccessToken().catch(() => null),
  ),
);

/** The review, read when the tab opens and again whenever the server's version moves. */
export function useTradeReview() {
  const state = useSyncExternalStore(review.subscribe, review.get, review.get);
  const rev = useApp((s) => s.tradeReviewRev);
  useEffect(() => void review.load(), []);
  useEffect(() => review.sawRev(rev), [rev]);
  return state;
}

/** A pause in typing this long saves it. */
const TYPED_MS = 700;

/**
 * Text being typed (the web's useTyped): saved after a pause, when the field is left, and when it
 * goes away. `value` from another device replaces it only while nothing typed here is waiting.
 */
export function useTyped(value: string, save: (text: string) => void) {
  const [text, setText] = useState<string | null>(null);
  const live = useRef({ save, waiting: null as string | null, timer: undefined as ReturnType<typeof setTimeout> | undefined });
  useEffect(() => {
    live.current.save = save;
  });
  const flush = () => {
    const l = live.current;
    clearTimeout(l.timer);
    if (l.waiting === null) return;
    const typed = l.waiting;
    l.waiting = null;
    l.save(typed);
  };
  const last = useRef(flush);
  useEffect(() => {
    last.current = flush;
  });
  useEffect(() => () => last.current(), []);
  return {
    value: text ?? value,
    onChangeText(next: string) {
      setText(next);
      live.current.waiting = next;
      clearTimeout(live.current.timer);
      live.current.timer = setTimeout(() => last.current(), TYPED_MS);
    },
    /** `keep`: what is there is not a value yet, so it stays to be corrected. */
    onBlur(keep = false) {
      flush();
      if (!keep) setText(null);
    },
  };
}
