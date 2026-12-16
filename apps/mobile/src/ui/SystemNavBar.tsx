import { themed } from "@stockwatcher/chart-native";
import { NavigationBar } from "expo-navigation-bar";
import { Platform, StyleSheet, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { systemNavBar } from "../theme";

// Android's system navigation bar (the |||, ○, < buttons) in the accent's deepest shade, the same
// in light and dark (owner, 2026-12-16: "the strongest shade of the main color").
//
// Since Android 15 every app draws edge to edge, so the system bar has no colour of its own: it is
// whatever the app paints under it, and with 3-button navigation Android also laid a translucent
// contrast scrim over that (the grey band under the tab bar). The scrim is switched off natively
// (app.config.ts, expo-navigation-bar `enforceContrast: false`); this band paints the inset, over
// everything the app draws there (the tab bar's own surface stops at the inset's top edge), and the
// buttons are drawn white on it (`style="light"`, also set natively so the first frame matches).
//
// Rendered once at the root and again inside every full-screen <Modal> that draws under the bar
// (`navigationBarTranslucent`): a modal is its own window, and the root's band is not in it. With
// gesture navigation the inset is the thin handle strip; on iOS the home indicator floats over
// the app, so nothing is drawn there.
export function SystemNavBar() {
  const { bottom } = useSafeAreaInsets();
  if (Platform.OS !== "android") return null;
  return (
    <>
      <NavigationBar style="light" />
      {bottom > 0 ? <View pointerEvents="none" style={[styles.band, { height: bottom }]} /> : null}
    </>
  );
}

// themed() like every sheet here (theme.test.ts), though the colour is the same in both themes.
const styles = themed(() => StyleSheet.create({
  band: { position: "absolute", left: 0, right: 0, bottom: 0, backgroundColor: systemNavBar },
}));
