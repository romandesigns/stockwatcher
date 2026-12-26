import { useThemeVersion } from "@stockwatcher/chart-native";
import { DarkTheme, DefaultTheme, NavigationContainer, type LinkingOptions, type Theme } from "@react-navigation/native";
import * as Linking from "expo-linking";
import { StatusBar } from "expo-status-bar";
import { useMemo } from "react";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { SafeAreaProvider } from "react-native-safe-area-context";

import { ValuesSheet } from "./glyphs/ValuesSheet";
import { OpportunitySheet } from "./opportunity/OpportunitySheet";
import { AlertSheet } from "./alerts/AlertSheet";
import { useFiredBanner } from "./alerts/useFiredBanner";
import { ErrorBoundary } from "./ErrorBoundary";
import { flushNavigation, navigationRef } from "./navigation/ref";
import { RootStack, type RootStackParamList } from "./navigation/RootStack";
import { colors } from "./theme";
import { useAppliedTheme, useThemeStore } from "./themeStore";
import { SystemNavBar } from "./ui/SystemNavBar";
import { Toaster } from "./ui/Toaster";
import { useForegroundUpdates } from "./updates/useForegroundUpdates";

// Deep links: stockwatcher:// opens the dashboard, stockwatcher://chart the chart tab,
// stockwatcher://ticker/CJMB that ticker's chart modal (scheme set in app.config.ts). A ticker link
// arriving while the modal shows another ticker replaces its params (React Navigation's navigate
// to the focused route), so the modal shows the linked ticker, never the old one.
const linking: LinkingOptions<RootStackParamList> = {
  prefixes: [Linking.createURL("/")],
  config: {
    screens: {
      Home: {
        screens: {
          Dashboard: "",
          Chart: "chart",
          Alerts: "alerts",
        },
      },
      TickerChart: { path: "ticker/:symbol", parse: { symbol: (s: string) => s.trim().toUpperCase() } },
    },
  },
};

// React Navigation's theme mapped onto src/theme.ts, so its containers
// never flash its own default colours between screens. Rebuilt per theme (light mode, 2026-12-06).
function navigationThemeFor(dark: boolean): Theme {
  const base = dark ? DarkTheme : DefaultTheme;
  return {
    ...base,
    dark,
    colors: {
      ...base.colors,
      primary: colors.accent,
      background: colors.bg,
      card: colors.bgPanel,
      text: colors.text,
      // No borders (owner rule): the hairlines React Navigation draws under
      // headers and above tab bars take the panel colour, so they vanish.
      border: colors.bgPanel,
      notification: colors.critical,
    },
  };
}

export default function App() {
  useThemeVersion();
  // Checks for OTA updates whenever the app returns to the foreground.
  // Renders nothing; the downloaded update applies on the next cold start.
  useForegroundUpdates();
  // Price alerts: the phone's push token (no prompt at launch) and the in-app banner on a fire.
  useFiredBanner();
  // The theme (System / Dark / Light, owner 2026-12-06): resolved against the OS appearance, live.
  useAppliedTheme();
  const theme = useThemeStore((st) => st.theme);
  const navigationTheme = useMemo(() => navigationThemeFor(theme === "dark"), [theme]);

  return (
    <GestureHandlerRootView style={{ flex: 1, backgroundColor: colors.bg }}>
      <SafeAreaProvider>
        <ErrorBoundary>
          <NavigationContainer ref={navigationRef} linking={linking} theme={navigationTheme} onReady={flushNavigation}>
            <RootStack />
          </NavigationContainer>
        </ErrorBoundary>
        {/* The full alert sheet (chart "More options", the Alerts tab), once for every screen. */}
        <AlertSheet />
        {/* A panel row's values (press-and-hold on a row), once for every screen. */}
        <ValuesSheet />
        <OpportunitySheet />
        {/* Over every screen and above the tab bar ("Copied AAL", an alert's Undo, a fired alert). */}
        <Toaster />
        {/* Android's navigation bar in the accent's deepest shade, over every screen. */}
        <SystemNavBar />
        <StatusBar style={theme === "dark" ? "light" : "dark"} />
      </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}
