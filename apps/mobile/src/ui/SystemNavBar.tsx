import { liveTheme, themed, useThemeVersion } from "@stockwatcher/chart-native";
import { NavigationBar } from "expo-navigation-bar";
import { Platform, StyleSheet, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { systemNavBar } from "../theme";

// Android's system navigation bar (the |||, ○, < buttons) in the tab bar's colour one step lighter,
// following the theme (owner, 2026-12-16: "the same colour as the tab bar but a little lighter").
//
// Since Android 15 every app draws edge to edge, so the system bar has no colour of its own: it is
// whatever the app paints under it, and with 3-button navigation Android also laid a translucent
// contrast scrim over that (the grey band under the tab bar). The scrim is switched off natively
// (app.config.ts, expo-navigation-bar `enforceContrast: false`); this band paints the inset, over
// everything the app draws there (the tab bar's own surface stops at the inset's top edge), and the
// buttons follow the band: light on the dark theme's band, dark on the light theme's. The native
// default is light buttons (app.config.ts), so a light-theme launch shows them light for the frames
// before this mounts; switching the style at run time needs no native change (expo-navigation-bar
// setStyle -> isAppearanceLightNavigationBars, honoured because the scrim is off).
//
// Rendered once at the root and again inside every full-screen <Modal> that draws under the bar
// (`navigationBarTranslucent`): a modal is its own window, and the root's band is not in it. With
// gesture navigation the inset is the thin handle strip; on iOS the home indicator floats over
// the app, so nothing is drawn there.
export function SystemNavBar() {
  useThemeVersion();
  const dark = liveTheme().dark;
  const { bottom } = useSafeAreaInsets();
  if (Platform.OS !== "android") return null;
  return (
    <>
      <NavigationBar style={dark ? "light" : "dark"} />
      {bottom > 0 ? <View pointerEvents="none" style={[styles.band, { height: bottom }]} /> : null}
    </>
  );
}

// themed(): rebuilt on a theme change, like every sheet here (theme.test.ts).
const styles = themed(() => StyleSheet.create({
  band: { position: "absolute", left: 0, right: 0, bottom: 0, backgroundColor: systemNavBar() },
}));
