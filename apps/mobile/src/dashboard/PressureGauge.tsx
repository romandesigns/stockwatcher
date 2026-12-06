import { easeOut } from "@stockwatcher/chart-core";
import { themed, UI, useThemeVersion } from "@stockwatcher/chart-native";
import { GAUGE, gaugeCaption, gaugeEnd, gaugeGeometry, gaugeTone } from "@stockwatcher/shared";
import { useEffect, useRef, useState } from "react";
import Svg, { Circle, Path, Text as SvgText } from "react-native-svg";

import { fonts } from "../theme";

const SWEEP_MS = 300;

/** The value sliding to a new reading (ease-out), or jumping with reduced motion. */
function useSweep(target: number, reducedMotion: boolean): number {
  const [value, setValue] = useState(target);
  const current = useRef(target);
  useEffect(() => {
    // Reduced motion shows the target as is (below); only remember it for a later sweep.
    if (reducedMotion) {
      current.current = target;
      return;
    }
    const from = current.current;
    if (from === target) return;
    const start = performance.now();
    let frame = 0;
    const step = () => {
      const v = easeOut(from, target, performance.now() - start, SWEEP_MS);
      current.current = v;
      setValue(v);
      if (v !== target) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target, reducedMotion]);
  return reducedMotion ? target : value;
}

const FILL = themed(() => ({ good: UI.good, critical: UI.critical, halted: UI.textFaint } as const));

/**
 * The Halt watcher's gauge for React Native (react-native-svg; the web's PressureGauge, design
 * canvas "Halt Watcher" option A "fill"): a radial half ring filled in proportion to a 0–100
 * `value` (the halt risk since 2026-10-20; the prop was `pressure` before), in the colour of the
 * side the build-up pushes (green toward limit up, red toward limit down), the reading inside the
 * ring and "limit-up/limit-down risk" under it. Halted: a grey fill, the frozen value shown.
 *
 * `compact` (the dashboard's strip, "visual, not numeric", owner decision 7, 2026-12-06): the
 * number is off the ring (it is in the accessible name and the row's values sheet) and an end dot
 * marks the reading instead (shared gaugeEnd), so the fill reads without its number.
 */
export function PressureGauge({ value, side, halted, label, width, reducedMotion, compact = false, stale = false }: { value: number; side: "bull" | "bear"; halted: boolean; label: string; width: number; reducedMotion: boolean; /** The one-row strip's mini ring: no caption, the reading larger (a caption is unreadable at ~56 px). */ compact?: boolean; stale?: boolean }) {
  useThemeVersion();
  const shown = useSweep(Math.max(0, Math.min(100, Math.round(value))), reducedMotion || stale);
  const g = gaugeGeometry(shown);
  const neutral = halted || stale;
  const tone = gaugeTone(side, neutral);
  const ink = neutral ? UI.textFaint : UI.text;
  return (
    <Svg width={width} height={(width * GAUGE.height) / GAUGE.width} viewBox={`0 0 ${GAUGE.width} ${GAUGE.height}`} accessible accessibilityRole="image" accessibilityLabel={label}>
      <Path d={g.track} fill="none" stroke={UI.raised} strokeWidth={GAUGE.stroke} strokeLinecap="round" />
      {g.value && <Path d={g.value} fill="none" stroke={FILL[tone]} strokeOpacity={neutral ? 0.55 : 1} strokeWidth={GAUGE.stroke} strokeLinecap="round" />}
      {compact ? (
        <Circle cx={gaugeEnd(shown).x} cy={gaugeEnd(shown).y} r={GAUGE.stroke * 0.62} fill={FILL[tone]} fillOpacity={neutral ? 0.55 : 1} stroke={UI.panel} strokeWidth={GAUGE.stroke * 0.25} />
      ) : (
        <>
          <SvgText x={GAUGE.cx} y={90} textAnchor="middle" fill={ink} fontSize={36} fontFamily={fonts.semibold}>
            {String(g.label)}
          </SvgText>
          <SvgText x={GAUGE.cx} y={110} textAnchor="middle" fill={UI.textDim} fontSize={12} fontFamily={fonts.regular}>
            {stale ? "last known risk" : gaugeCaption(side, halted)}
          </SvgText>
        </>
      )}
    </Svg>
  );
}
