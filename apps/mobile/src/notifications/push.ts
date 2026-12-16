import * as Device from "expo-device";
import * as Notifications from "expo-notifications";
import { AppState, Platform } from "react-native";

import { navigateToAlerts, openTickerChart } from "../navigation/ref";
import { getPreference, setPreference } from "../storage/preferences";
import { showToast } from "../ui/toast";
import { copyTicker } from "../ui/useTickerPress";
import { handleCopyTickerResponse } from "./copyTickerAction";
import { createResponseRouter, notificationTarget, type NotificationTarget } from "./route";
import { configureForegroundPresentation, drawingTonesSupported, registerForPushNotifications } from "./setup";

// Phone alerts (crates/server/src/alerts/push.rs): this phone's Expo push token, registered with
// the server so it can reach the phone while the app is closed. The token is per device and never
// synced; it goes to the server in `push.register` on every connection (idempotent), so a server
// that lost its device list, or a token Expo rotated, heals on the next connect.
//
// Asking for permission is a user action (the Alerts tab's "Turn on phone alerts"), never a
// launch-time prompt; at launch a token is only refreshed when permission was already given.

const KEY = "push.token";
let token: string | null = null;
const listeners = new Set<(t: string | null) => void>();

/** The token this phone registers, once known (synchronous, for the feeds' welcome). */
export function pushToken(): string | null {
  return token;
}

export function subscribePushToken(fn: (t: string | null) => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

function setToken(t: string | null) {
  token = t;
  void setPreference(KEY, t).catch(() => {});
  listeners.forEach((l) => l(t));
}

/**
 * What `push.register` carries besides the token: a name for the server's log and list, and
 * whether this binary has the drawing tone channels (the server sends a drawing alert's push on a
 * tone channel only to a phone that says true; setup.ts drawingTonesSupported).
 */
export function deviceInfo(): { platform: string; name: string; drawingTones: boolean } {
  return { platform: Platform.OS, name: Device.modelName ?? Device.deviceName ?? Platform.OS, drawingTones: drawingTonesSupported() };
}

/** Where a tap goes: a ticker's notification opens THAT ticker's chart (route.ts), anything else the Alerts tab. */
export function goToTarget(target: NotificationTarget): void {
  if (target.to === "chart") openTickerChart(target.symbol, undefined, undefined, target.noticeContext);
  else navigateToAlerts();
}

// One router for the app's life: the tap that launched the app comes both from
// getLastNotificationResponse and from the listener, and is routed once; after each tap the native
// "last response" is cleared, so nothing can replay an old tap over a chart opened since (a JS
// reload, a remounted root running initPush again, then reading the old response).
const route = createResponseRouter(goToTarget, { clearLast: () => Notifications.clearLastNotificationResponse() });
let listening = false;
/** When the response listener started (a "Copy ticker" press queued from before is not redone). */
let listeningSince = 0;

/** A notification response: "Copy ticker" copies and opens nothing (copyTickerAction.ts); a tap is routed. */
function openFrom(response: Notifications.NotificationResponse | null): void {
  if (
    response &&
    handleCopyTickerResponse(
      response,
      { active: AppState.currentState === "active", listeningForMs: Date.now() - listeningSince },
      copyTicker,
    )
  ) {
    return;
  }
  route(response);
}

/**
 * A notification that arrives while the app is open becomes a toast; tapping it goes exactly where
 * tapping the push would (goToTarget, the same target and chart context from route.ts), so the
 * open chart is replaced by that ticker the same way. The tray copy is removed on tap, since it
 * has been acted on. Returns false (show the system banner) when there is nothing to show.
 */
function showInApp(n: Notifications.Notification): boolean {
  // Only the server's pushes: the app's own local notifications (a drawing alert's tone) keep
  // the system banner, and their fire already has its own in-app banner with "Got it".
  if ((n.request.trigger as { type?: string } | null)?.type !== "push") return false;
  const { title, body, data } = n.request.content;
  const text = [title, body].filter((s): s is string => !!s && s.trim().length > 0).join(" · ");
  if (!text) return false;
  const target = notificationTarget(data);
  const id = n.request.identifier;
  showToast(text, {
    icon: "bell",
    ms: 8000,
    lines: 3,
    tapAnywhere: true,
    action: {
      label: target.to === "chart" ? "Chart" : "Alerts",
      run: () => {
        goToTarget(target);
        void Notifications.dismissNotificationAsync(id).catch(() => {});
      },
    },
  });
  return true;
}

/**
 * At launch: the stored token at once, then a fresh one when permission is already granted (no
 * prompt). Also routes a tapped notification (src/notifications/route.ts), including the one
 * that opened the app from closed.
 */
export async function initPush(): Promise<void> {
  configureForegroundPresentation(showInApp);
  // Once: initPush runs again whenever the root remounts (an Activity recreated in the
  // background), and each extra listener would route every later tap again.
  if (!listening) {
    listening = true;
    listeningSince = Date.now();
    Notifications.addNotificationResponseReceivedListener(openFrom);
  }
  try {
    openFrom(Notifications.getLastNotificationResponse());
  } catch {
    // Not available on this platform/build: a cold-start tap just opens the app.
  }
  token = await getPreference<string>(KEY).catch(() => null);
  try {
    const perm = await Notifications.getPermissionsAsync();
    if (perm.granted) {
      const r = await registerForPushNotifications();
      if (r.status === "granted" && r.expoPushToken !== token) setToken(r.expoPushToken);
    }
  } catch {
    // An emulator or a build without push: in-app alerts still work.
  }
}

/** The Alerts tab's "Turn on phone alerts": asks for permission, then registers. */
export async function enablePush(): Promise<"granted" | "denied" | string> {
  try {
    const r = await registerForPushNotifications();
    if (r.status === "granted") {
      setToken(r.expoPushToken);
      return "granted";
    }
    return r.status === "denied" ? "denied" : r.reason;
  } catch (e) {
    // Android without FCM credentials in the build (google-services.json) cannot get a token:
    // say so instead of failing silently. In-app alerts still work.
    return `Phone alerts are not available in this build (${e instanceof Error ? e.message : String(e)}).`;
  }
}
