import type { ReactNode } from "react";
import { Pressable, type PressableProps, type StyleProp, type ViewStyle } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue, withSpring, withTiming } from "react-native-reanimated";
import { uiPress, uiSpring } from "./motion.ts";

/** How far a pressed control gives. */
const GIVE = 0.05;

/**
 * A Pressable that gives under the finger and springs back. Only a transform of what it draws: the
 * touch target never moves or resizes. `outer` is its place in the parent's layout (flex, margins).
 */
export function PressSpring({ outer, reducedMotion, onPressIn, onPressOut, children, ...rest }: Omit<PressableProps, "children"> & { outer?: StyleProp<ViewStyle>; reducedMotion?: boolean; children: ReactNode }) {
  const down = useSharedValue(0);
  const give = useAnimatedStyle(() => ({ transform: [{ scale: 1 - down.get() * GIVE }] }));
  return (
    <Animated.View style={[outer, give]}>
      <Pressable
        {...rest}
        onPressIn={(e) => {
          if (!reducedMotion) down.set(withTiming(1, uiPress));
          onPressIn?.(e);
        }}
        onPressOut={(e) => {
          down.set(reducedMotion ? 0 : withSpring(0, uiSpring));
          onPressOut?.(e);
        }}
      >
        {children}
      </Pressable>
    </Animated.View>
  );
}
