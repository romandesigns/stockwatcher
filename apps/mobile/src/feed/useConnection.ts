import type { ConnectionStatus, MarketSource } from "@stockwatcher/shared";
import { useEffect, useState } from "react";
import { AppState } from "react-native";

import { loadSettingsSync } from "../settings/sync";
import { appActions, loadAppStore } from "../state/store";
import { getAccessToken, setAccessToken } from "../storage/secure";
import type { PhoneNotices } from "../notifications/runnersNoticeModel";
import { createMobileFeed, type MobileFeed } from "./serverFeed";

export interface MobileConnection {
  /** Null until the token, the synced cache and the app store have loaded. */
  ready: { feed: MobileFeed; token: string | null } | null;
  status: ConnectionStatus;
  /** Saves a token from the sign-in screen and reconnects with it. */
  signIn(token: string): void;
}

/** Every mounted connection: a sign-in on one tab reconnects the others too. */
const mounted = new Set<() => void>();

/**
 * A screen's connection to the server: the token from the keystore, the app store (the synced
 * cache and this phone's layout, so the screen opens with the last known state before the socket
 * connects) and a feed on its own socket. Each tab that shows market data owns one: the chart
 * tab's default slot plus the dashboard's 4 slots would exceed the server's 4 per connection,
 * and both tabs stay mounted. `source` is the server market the tab reads: `live` for the
 * dashboard, `replay` for the chart tab (the practice feature). `notices` (the dashboard's only)
 * takes the server's Runners notices for this phone's local banners (runnersNotices.ts).
 */
export function useConnection(client: string, source: MarketSource, notices?: PhoneNotices): MobileConnection {
  const [ready, setReady] = useState<(NonNullable<MobileConnection["ready"]> & { source: MarketSource; client: string; attempt: number }) | null>(null);
  const [status, setStatus] = useState<ConnectionStatus>("connecting");
  // Each sign-in restarts the connection with the new token.
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    const again = () => {
      setStatus("connecting");
      setAttempt((n) => n + 1);
    };
    mounted.add(again);
    return () => {
      mounted.delete(again);
    };
  }, []);
  useEffect(() => {
    let feed: MobileFeed | null = null;
    let alive = true;
    void Promise.all([getAccessToken().catch(() => null), loadSettingsSync(), loadAppStore()]).then(([token, sync]) => {
      if (!alive) return;
      feed = createMobileFeed(token, setStatus, sync, client, source, (m) => appActions().applyAlertsMessage(m), notices);
      setReady({ feed, token, source, client, attempt });
    });
    // Back in the foreground: the socket may have died while the app was away without closing
    // (Android drops it; JS timers, the liveness check's included, stop in the background), so a
    // chart opened now would be subscribed into nothing. Check it at once (shared ws.ts
    // `checkConnection`; the empty chart, 2026-11-15).
    const appState = AppState.addEventListener("change", (s) => {
      if (s === "active") feed?.checkConnection();
    });
    return () => {
      alive = false;
      appState.remove();
      feed?.close();
    };
  }, [attempt, client, source, notices]);
  return {
    // Effects load asynchronously. Never label the previous source's socket with the newly
    // selected source while its replacement is loading (the chart modal shares this feed).
    ready: ready?.source === source && ready.client === client && ready.attempt === attempt ? ready : null,
    status,
    signIn: (t) => {
      void setAccessToken(t).then(() => {
        for (const again of mounted) again();
      });
    },
  };
}
