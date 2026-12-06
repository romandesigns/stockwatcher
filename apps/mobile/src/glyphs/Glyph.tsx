import { glyphAria, type GlyphInk, type GlyphPart, type GlyphSpec, type Palette } from "@stockwatcher/shared";
import { memo, useEffect } from "react";
import { View, type StyleProp, type ViewStyle } from "react-native";
import Reanimated, { cancelAnimation, useAnimatedStyle, useSharedValue, withRepeat, withTiming } from "react-native-reanimated";
import Svg, { Circle, Path, Rect } from "react-native-svg";

import { useReducedMotion } from "../motion/useReducedMotion";
import { usePalette } from "../themeStore";

// The phone's renderer for @stockwatcher/shared glyphs.ts (owner, 2026-12-06, "visual, not
// numeric"): the same spec the web draws (apps/web/src/glyphs/Glyph.tsx), with each palette role
// mapped to the current palette. react-native-svg only (no NativeWind, no extra deps).

/** A role as a colour in `palette`; `current` is the host's `color` (else the glyph's own ink, else dim). */
export function inkOf(ink: GlyphInk | undefined, palette: Palette, current: string): string | undefined {
  switch (ink) {
    case undefined:
      return undefined;
    case "current":
      return current;
    case "text":
      return palette.text;
    case "dim":
      return palette.textDim;
    case "faint":
      return palette.textFaint;
    case "raised":
      return palette.bgRaised;
    case "row":
      return palette.bgRow;
    case "bg":
      return palette.bg;
    case "accent":
      return palette.accent;
    case "good":
      return palette.good;
    case "critical":
      return palette.critical;
    case "warning":
      return palette.warning;
    case "flame":
      return palette.flame;
  }
}

function Part({ p, palette, current }: { p: GlyphPart; palette: Palette; current: string }) {
  const fill = ("fill" in p ? inkOf(p.fill, palette, current) : undefined) ?? "none";
  const stroke = "stroke" in p ? inkOf(p.stroke, palette, current) : undefined;
  const common = {
    fill,
    ...(stroke ? { stroke } : {}),
    ...(p.op !== undefined ? { opacity: p.op } : {}),
    ...("sw" in p && p.sw ? { strokeWidth: p.sw } : {}),
    ...("cap" in p && p.cap ? { strokeLinecap: p.cap } : {}),
  };
  if (p.k === "rect") return <Rect x={p.x} y={p.y} width={p.w} height={p.h} rx={p.rx} {...common} />;
  if (p.k === "circle") return <Circle cx={p.cx} cy={p.cy} r={p.r} {...common} {...(p.dash ? { strokeDasharray: `${p.dash[0]} ${p.dash[1]}` } : {})} {...(p.rot ? { rotation: p.rot, origin: `${p.cx}, ${p.cy}` } : {})} />;
  return <Path d={p.d} {...common} {...(p.join ? { strokeLinejoin: p.join } : {})} />;
}

/** The bare SVG (no accessible name): for the values sheet's key column. */
export const GlyphSvg = memo(function GlyphSvg({ g, color, scale = 1 }: { g: GlyphSpec; color?: string; scale?: number }) {
  const palette = usePalette();
  const current = color ?? inkOf(g.ink, palette, palette.textDim) ?? palette.textDim;
  const pulse = g.pulse || g.parts.some((p) => p.pulse);
  const svg = (
    <Svg width={g.w * scale} height={g.h * scale} viewBox={`0 0 ${g.vw} ${g.vh}`}>
      {g.parts.map((p, i) => (
        <Part key={i} p={p} palette={palette} current={current} />
      ))}
    </Svg>
  );
  return pulse ? <Pulse>{svg}</Pulse> : svg;
});

/** A gentle opacity pulse for live glyphs; still under reduced motion. */
function Pulse({ children }: { children: React.ReactNode }) {
  const reduced = useReducedMotion();
  const o = useSharedValue(1);
  useEffect(() => {
    if (reduced) {
      cancelAnimation(o);
      o.set(1);
      return;
    }
    o.set(withRepeat(withTiming(0.4, { duration: 800 }), -1, true));
    return () => cancelAnimation(o);
  }, [reduced, o]);
  const style = useAnimatedStyle(() => ({ opacity: o.value }));
  return <Reanimated.View style={style}>{children}</Reanimated.View>;
}

/** One glyph in a row, with its exact value in the accessibility label. */
export const Glyph = memo(function Glyph({ g, color, style, testID }: { g: GlyphSpec | null | undefined; color?: string; style?: StyleProp<ViewStyle>; testID?: string }) {
  if (!g) return null;
  return (
    <View accessible accessibilityRole="image" accessibilityLabel={glyphAria(g)} style={style} testID={testID ?? `glyph-${g.kind}`}>
      <GlyphSvg g={g} color={color} />
    </View>
  );
});
