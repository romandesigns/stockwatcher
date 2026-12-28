import { useEffect, useRef } from "react";
import type { StyleProp, ViewStyle } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue } from "react-native-reanimated";
import { springTo } from "./motion.ts";

/**
 * The raised surface of the chosen one of `count` equal segments, springing to the next choice.
 * Behind the segments, which keep their place: only this moves. `width` is the row's inner width
 * and `gap` the space between segments; `inset` is the row's own padding.
 */
export function SlidingPill({ index, count, width, gap = 0, inset = 0, reducedMotion, style }: { index: number; count: number; width: number; gap?: number; inset?: number; reducedMotion?: boolean; style?: StyleProp<ViewStyle> }) {
  const one = count > 0 ? (width - gap * (count - 1)) / count : 0;
  const to = inset + index * (one + gap);
  const x = useSharedValue(to);
  // It slides for a new choice only: a row that is measured or resized puts it in place at once.
  const was = useRef({ one, index });
  useEffect(() => {
    const moved = was.current.one === one && was.current.index !== index;
    was.current = { one, index };
    x.set(moved ? springTo(to, reducedMotion ?? false) : to);
  }, [index, one, to, reducedMotion, x]);
  const at = useAnimatedStyle(() => ({ transform: [{ translateX: x.get() }] }));
  if (one <= 0 || index < 0) return null;
  return <Animated.View pointerEvents="none" style={[{ position: "absolute", left: 0, width: one }, style, at]} />;
}
