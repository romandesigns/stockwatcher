import { useCallback, useEffect, useState } from "react";

import { getPreference, setPreference } from "../storage/preferences";

const STOPPED_KEY = "replay-stopped";

/**
 * Whether this phone shows practice as stopped (the web's useReplayStopped). It is the device's own
 * (the replay is one shared clock, but which controls a screen shows is not), remembered between
 * launches. The clock wins: a replay playing, whoever started it, always shows the player, so
 * nothing ever runs behind a "stopped" button.
 */
export function useReplayStopped(playing: boolean): [boolean, (stopped: boolean) => void] {
  const [stopped, setStopped] = useState(true);
  useEffect(() => {
    let mounted = true;
    getPreference<boolean>(STOPPED_KEY)
      .then((v) => mounted && v === false && setStopped(false))
      .catch(() => {});
    return () => {
      mounted = false;
    };
  }, []);
  const set = useCallback((v: boolean) => {
    setStopped(v);
    void setPreference(STOPPED_KEY, v).catch(() => {});
  }, []);
  // Remembered too (an effect: the render only adjusts its own state).
  useEffect(() => {
    if (playing) void setPreference(STOPPED_KEY, false).catch(() => {});
  }, [playing]);
  if (playing && stopped) setStopped(false);
  return [stopped && !playing, set];
}
