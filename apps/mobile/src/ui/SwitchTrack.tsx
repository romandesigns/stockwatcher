import { themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { useEffect, useState } from "react";
import { AccessibilityInfo, Animated, Easing, StyleSheet, View } from "react-native";

/** The drawing of an on/off switch; the row around it is the Pressable with the switch role. */
export function SwitchTrack({ on }: { on: boolean }) {
  useThemeVersion();
  // The knob slides (smooth motion), or jumps with reduced motion on.
  const [x] = useState(() => new Animated.Value(on ? 1 : 0));
  useEffect(() => {
    let cancelled = false;
    void AccessibilityInfo.isReduceMotionEnabled()
      .catch(() => false)
      .then((reduced) => {
        if (cancelled) return;
        if (reduced) x.setValue(on ? 1 : 0);
        else Animated.timing(x, { toValue: on ? 1 : 0, duration: 160, easing: Easing.out(Easing.cubic), useNativeDriver: true }).start();
      });
    return () => {
      cancelled = true;
    };
  }, [on, x]);
  return (
    <View style={[s.track, on && { backgroundColor: UI.accent }]}>
      <Animated.View style={[s.knob, { transform: [{ translateX: x.interpolate({ inputRange: [0, 1], outputRange: [0, 14] }) }] }]} />
    </View>
  );
}

const s = themed(() => StyleSheet.create({
  track: { width: 34, height: 20, borderRadius: 10, backgroundColor: UI.raised, padding: 3 },
  knob: { width: 14, height: 14, borderRadius: 7, backgroundColor: UI.text },
}));
