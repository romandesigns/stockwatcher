import { authenticatedFetch, EMPTY_NOTICES, NOTICES_NEED_UPDATE, noticeRowsReady, parseNoticeLog, type NoticeLogWire, type NoticesChannel, type NoticesState } from "@stockwatcher/shared";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";

import { SERVER_URL } from "../feed/server";
import { getAccessToken } from "../storage/secure";

export type NoticeLoad = { state: "loading" } | { state: "error"; message: string } | { state: "ok"; log: NoticeLogWire };
const LOADING: NoticeLoad = { state: "loading" };
const NEEDS_UPDATE: NoticeLoad = { state: "error", message: NOTICES_NEED_UPDATE };
const NOOP = () => {};

/** Only a log the server assembled (`notices.rows.v1`): its rows carry their status and words. */
const loadOf = (log: NoticeLogWire): NoticeLoad => (noticeRowsReady(log) ? { state: "ok", log } : NEEDS_UPDATE);

/**
 * The log for `day` (null = today, the server's ET date), the web's useNoticeLog on the phone.
 *
 * Today, with `channel` (the dashboard feed's `notices`): the server pushes it (`notices.v1`,
 * crates/server/src/notices.rs), a snapshot then one append per ledger line, and there is no HTTP
 * at all. Loading until the snapshot, also while the connection is still opening; a server whose
 * welcome lacks the feature needs an update, and the log says so. A past day, or today without a
 * channel, is one GET /api/notices: a past day's file no longer changes.
 */
export function useNoticeLog(day: string | null, channel?: NoticesChannel): NoticeLoad {
  // Only today is pushed: a past day never subscribes.
  const pushable = day === null && channel !== undefined;
  const subscribe = useCallback((cb: () => void) => (pushable && channel ? channel.subscribe(cb) : NOOP), [pushable, channel]);
  const get = useCallback((): NoticesState => (pushable && channel ? channel.get() : EMPTY_NOTICES), [pushable, channel]);
  const pushed = useSyncExternalStore(subscribe, get);

  // Keyed by the day it is for, so switching day reads as loading without a reset in the effect.
  const [got, setGot] = useState<{ day: string | null; load: NoticeLoad } | null>(null);
  useEffect(() => {
    if (pushable) return;
    let alive = true;
    const fetchOnce = async () => {
      try {
        const token = await getAccessToken();
        const q = day ? `?day=${encodeURIComponent(day)}` : "";
        const res = await authenticatedFetch(`${SERVER_URL}/api/notices${q}`, token);
        if (!res.ok) throw new Error(`The server answered ${res.status}.`);
        const log = parseNoticeLog(await res.json());
        if (!log) throw new Error("The server's answer was not a notification log.");
        if (alive) setGot({ day, load: loadOf(log) });
      } catch (e) {
        const message = e instanceof Error && e.name === "UnauthorizedError" ? "Sign in to see the notification log." : e instanceof Error ? e.message : String(e);
        if (alive) setGot({ day, load: { state: "error", message } });
      }
    };
    void fetchOnce();
    return () => {
      alive = false;
    };
  }, [day, pushable]);

  if (pushable) return pushed.log ? loadOf(pushed.log) : pushed.available === false ? NEEDS_UPDATE : LOADING;
  return got && got.day === day ? got.load : LOADING;
}
