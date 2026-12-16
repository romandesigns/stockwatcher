import type { ConfigContext, ExpoConfig } from "expo/config";

// Names and ids are fixed in docs/CONVENTIONS.md ("Names, ports, URLs").
// The EAS project was created by the owner and linked with `eas init --id`;
// changing the id or owner here points builds and updates at another project.
const EAS_PROJECT_ID = "b43c471a-3d47-4904-bd31-a7f5797ee45a";
const APP_ID = "io.wavystyle.stockwatcher";

// Dominant background from src/theme.ts, repeated here because app config
// runs in Node at build time and cannot import app code.
const BACKGROUND = "#0f1216";

// Android push needs Firebase Cloud Messaging: without google-services.json in the build,
// getExpoPushTokenAsync throws and no phone can register (found 2026-10-22, when no Runners or
// burst push had ever been delivered). The file is committed, not an EAS file variable: it is
// client config, not a secret (Firebase ships it inside every APK), and the fingerprint runtime
// version must hash the same file on the GitHub runner that queues the build as on EAS. With an
// EAS-only file the runner's fingerprint lacked it and the build failed with "Runtime version
// mismatch". The FCM v1 service-account key that lets Expo SEND is the secret; it is an EAS
// credential and never in the repo.
export default ({ config }: ConfigContext): ExpoConfig => ({
  ...config,
  name: "stockwatcher",
  slug: "stockwatcher",
  owner: "creativecoder87",
  // The store version. EAS keeps versionCode/buildNumber remotely
  // (eas.json appVersionSource: "remote"), so they are not set here.
  // 0.2.0: the first binary with the drawing alerts' tones (src/notifications/toneSupport.ts gates
  // the tone channels on this native version, which an OTA update cannot change).
  version: "0.2.0",
  scheme: "stockwatcher",
  platforms: ["android", "ios"],
  orientation: "portrait",
  icon: "./assets/icon.png",
  // Light mode (owner, 2026-12-06): "automatic" so the OS reports its dark/light setting to the
  // app (Settings → Appearance → System follows it; src/themeStore.ts). With "dark" the OS always
  // answers dark. A native setting: it reaches phones with the next binary, not an OTA update.
  // The splash and window background stay the dark brand colour until the JS theme applies.
  userInterfaceStyle: "automatic",
  backgroundColor: BACKGROUND,

  // Fingerprint: an OTA update only reaches binaries whose native layer
  // hashes the same, so a JS-only push never lands on an incompatible APK.
  // release.yml compares this hash with the latest preview build to decide
  // whether a new APK is needed.
  runtimeVersion: { policy: "fingerprint" },
  updates: {
    url: `https://u.expo.dev/${EAS_PROJECT_ID}`,
    checkAutomatically: "ON_LOAD",
    // Never block launch waiting for the network: start on the cached
    // bundle and apply a fresh download on the next start (or on
    // "Restart to update", see src/updates/).
    fallbackToCacheTimeout: 0,
  },

  ios: {
    bundleIdentifier: APP_ID,
    supportsTablet: true,
    // SDK 56+ reads the deployment target here (expo-build-properties'
    // ios.deploymentTarget is deprecated). 16.4 is expo-modules-core's floor
    // in SDK 58.
    deploymentTarget: "16.4",
    infoPlist: {
      ITSAppUsesNonExemptEncryption: false,
    },
  },
  android: {
    package: APP_ID,
    googleServicesFile: "./google-services.json",
    adaptiveIcon: {
      backgroundColor: BACKGROUND,
      foregroundImage: "./assets/android-icon-foreground.png",
      backgroundImage: "./assets/android-icon-background.png",
      monochromeImage: "./assets/android-icon-monochrome.png",
    },
    // Off until the first pushed screen exists. Turning it on means the
    // system back preview must play the same motion spec as the in-app
    // back (CLAUDE.md "Screen transitions and motion", rule 4), and the
    // transitions library has no built-in integration for that yet.
    predictiveBackGestureEnabled: false,
  },

  plugins: [
    [
      "expo-build-properties",
      {
        // RN 0.88's own defaults (react-native/gradle/libs.versions.toml),
        // stated explicitly so a later SDK bump shows up as a reviewed diff.
        // Kotlin is left to the SDK: restating it only creates a pin that
        // every upgrade has to chase.
        android: {
          minSdkVersion: 24,
          compileSdkVersion: 37,
          targetSdkVersion: 36,
        },
      },
    ],
    [
      "expo-splash-screen",
      {
        image: "./assets/splash-icon.png",
        imageWidth: 160,
        resizeMode: "contain",
        backgroundColor: BACKGROUND,
      },
    ],
    [
      "expo-font",
      {
        // Bundled into the binary (Geist, SIL OFL 1.1): no runtime fetch
        // and no load delay. The same family as the web app.
        fonts: [
          "./node_modules/@expo-google-fonts/geist/400Regular/Geist_400Regular.ttf",
          "./node_modules/@expo-google-fonts/geist/600SemiBold/Geist_600SemiBold.ttf",
        ],
      },
    ],
    [
      "expo-notifications",
      {
        // Android draws this as a white silhouette in the status bar.
        icon: "./assets/android-icon-monochrome.png",
        color: "#8b9cff",
        defaultChannel: "alerts",
        // Drawing alerts' tones, one per channel (src/notifications/setup.ts DRAWING_CHANNELS),
        // rendered by scripts/tones.ts. Bundled: a channel's sound must be a file in the app.
        sounds: ["./assets/sounds/drawing_up.wav", "./assets/sounds/drawing_down.wav", "./assets/sounds/drawing_stop.wav"],
      },
    ],
    [
      "expo-secure-store",
      {
        // The access token must not be restored onto another device from
        // an Android cloud backup.
        configureAndroidBackup: true,
      },
    ],
    [
      "expo-navigation-bar",
      {
        // Android 15 lays a translucent grey scrim over the 3-button navigation bar unless the
        // app opts out; the app paints that inset itself in the accent's deepest shade
        // (src/ui/SystemNavBar.tsx), so the scrim only greyed it. "light" = white buttons, the
        // same at launch as after the JS applies it. Native: reaches phones with the next binary.
        enforceContrast: false,
        style: "light",
      },
    ],
    "expo-localization",
    "expo-dev-client",
    // Native builds one module at a time: Skia's C++ ran the EAS worker out of memory otherwise.
    "./plugins/withLowMemoryNativeBuild",
  ],

  extra: {
    eas: { projectId: EAS_PROJECT_ID },
  },
});
