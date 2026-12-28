import { themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import * as Updates from "expo-updates";
import { useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

import { fonts } from "../theme";
import { updateLine, type UpdateFacts } from "./updateLine";

/**
 * The foot of Settings: which version this phone runs, and a Restart when a newer one has arrived
 * (2026-12-28: an update runs only from the next cold start, so after a release there was no way
 * to tell whether the phone had it). A tap looks for one now.
 */
export function UpdateFooter() {
  useThemeVersion();
  const { currentlyRunning, isUpdatePending, isChecking, isDownloading } = Updates.useUpdates();
  const [result, setResult] = useState<UpdateFacts["result"]>(null);
  // A development build runs what Metro sends: there is no version to name.
  if (__DEV__ || !Updates.isEnabled) return null;
  const made = currentlyRunning.createdAt?.toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) ?? null;
  const line = updateLine({ ready: isUpdatePending, busy: isChecking || isDownloading, result, made });
  const check = async () => {
    setResult(null);
    try {
      const found = await Updates.checkForUpdateAsync();
      // A fetched one shows as ready by itself (useUpdates).
      if (found.isAvailable) await Updates.fetchUpdateAsync();
      else setResult("newest");
    } catch {
      setResult("failed");
    }
  };
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={line.action === "restart" ? "New version ready, restart the app" : line.text}
      accessibilityHint={line.action === "check" ? "Looks for a new version" : undefined}
      disabled={line.action === null}
      onPress={() => (line.action === "restart" ? void Updates.reloadAsync().catch(() => setResult("failed")) : void check())}
      style={({ pressed }) => [styles.foot, pressed && { opacity: 0.6 }]}
    >
      <Text style={styles.text} accessibilityLiveRegion="polite">{line.text}</Text>
      {line.action === "restart" && (
        <View style={styles.restart}>
          <Text style={styles.restartText}>Restart</Text>
        </View>
      )}
    </Pressable>
  );
}

const styles = themed(() => StyleSheet.create({
  foot: { minHeight: 48, flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 10 },
  text: { flexShrink: 1, color: UI.textDim, fontFamily: fonts.regular, fontSize: 12 },
  // The one accent on the sheet, and only when there is something to do.
  restart: { height: 32, borderRadius: 10, paddingHorizontal: 12, justifyContent: "center", backgroundColor: UI.accent },
  restartText: { color: UI.accentFg, fontFamily: fonts.semibold, fontSize: 13 },
}));
