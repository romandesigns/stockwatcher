// The server's market clock for a panel whose timers tick once a second (clock.v1): the halt
// watcher's pause ring and the News pending timers. They ran on the device's own clock (or stood
// still between board frames), so they were off by however wrong the phone's clock was, and a
// paused or sped-up replay's were simply wrong. `replay.clock` frames come at least once a second
// live and about four times a second from a playing replay.

export interface ServerClock {
  /** The market clock a render should use, epoch ms; null without one (an older server). */
  shown(): number | null;
  /** Whether the connected server decides time. Returns whether `shown()` changed. */
  setAvailable(on: boolean): boolean;
  /**
   * One clock frame. Returns whether it is worth a render: the second turned over, or the clock
   * went back (a seek). `draw` false (no timer on screen) keeps the time and asks for nothing.
   */
  apply(nowMs: number, draw: boolean): boolean;
  /** Before a render for another reason: takes the latest frame. */
  sync(): void;
}

export function createServerClock(): ServerClock {
  let available = false;
  let latest: number | null = null;
  let shown: number | null = null;
  return {
    shown: () => shown,
    setAvailable(on) {
      if (on === available) return false;
      available = on;
      if (on) return false;
      latest = null;
      const changed = shown !== null;
      shown = null;
      return changed;
    },
    apply(nowMs, draw) {
      if (!available || !Number.isFinite(nowMs)) return false;
      latest = nowMs;
      if (!draw || (shown !== null && Math.floor(nowMs / 1000) === Math.floor(shown / 1000))) return false;
      shown = nowMs;
      return true;
    },
    sync() {
      shown = latest;
    },
  };
}
