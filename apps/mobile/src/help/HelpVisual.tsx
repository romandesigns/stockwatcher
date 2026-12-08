import type { IconName } from "@stockwatcher/chart-core";
import { AccountBadge, Icon } from "@stockwatcher/chart-native";
import { confidenceView, HELP_GAUGE, HELP_SPARK, helpSampleFlame, helpSampleValues, quoteWarningView, spreadView, type HelpSampleId, type HelpVisual as Visual } from "@stockwatcher/shared";
import type { ReactNode } from "react";
import { Text, View } from "react-native";

import { ConfidenceChip } from "../dashboard/ConfidenceChip";
import { NoQuoteChip } from "../dashboard/NoQuoteChip";
import { PressureGauge } from "../dashboard/PressureGauge";
import { Flame, MarksLine, RowLine } from "../dashboard/RowMarks";
import { SpreadChip } from "../dashboard/SpreadChip";
import { GlyphSvg, inkOf } from "../glyphs/Glyph";
import { ValueList } from "../glyphs/ValuesSheet";
import { colors, fonts } from "../theme";
import { usePalette } from "../themeStore";

// The phone's twin of apps/web src/help/HelpVisual.tsx: every Help item drawn by the app's own
// renderers (the shared glyph specs, chart-core's icons, the rows' MarksLine, the chips, gauge,
// sparkline and values list the panels use). A sample this app has no component for (the
// spiking chip, the grouped-alert count and the web's menu badge) draws its fallback.

type Sample = (arg: string | undefined, reducedMotion: boolean) => ReactNode | null;

const SAMPLES: Record<HelpSampleId, Sample> = {
  confidenceChip: (_a, rm) => <ConfidenceChip confidence={confidenceView("high")} reducedMotion={rm} compact />,
  spreadChip: (arg, rm) => <SpreadChip spread={spreadView(Number(arg ?? 42))} reducedMotion={rm} />,
  noQuoteChip: (_a, rm) => <NoQuoteChip warning={quoteWarningView(true)} reducedMotion={rm} compact />,
  spikeChip: () => null,
  alertCountChip: () => null,
  haltGauge: (arg, rm) => {
    const g = HELP_GAUGE[arg ?? "bull"] ?? HELP_GAUGE.bull!;
    return <PressureGauge value={g.value} side={g.side} halted={g.halted} label={g.label} width={40} reducedMotion={rm} compact />;
  },
  sparkline: () => <RowLine line={HELP_SPARK.line} tail={HELP_SPARK.tail} trigger={HELP_SPARK.trigger} width={72} height={26} color={colors.good} />,
  flame: () => <Flame flame={helpSampleFlame()} />,
  values: () => (
    <View style={{ width: 208 }}>
      <ValueList lines={helpSampleValues()} />
    </View>
  ),
  navBadge: () => null,
  accountBadge: () => <AccountBadge state={null} />,
};

/** One help visual, drawn by the app's own renderer. */
export function HelpVisual({ v, small = false, reducedMotion }: { v: Visual; small?: boolean; reducedMotion: boolean }) {
  const palette = usePalette();
  switch (v.t) {
    case "glyph":
      // Tiles are 96 dp and state keys 60 dp: a wide glyph (the Δ bar) scales down to fit.
      return <GlyphSvg g={v.g} scale={Math.min(small ? 1.15 : 1.5, (small ? 58 : 76) / v.g.w)} />;
    case "icon": {
      const color = inkOf(v.ink ?? "dim", palette, palette.textDim) ?? palette.textDim;
      const el = <Icon name={v.name as IconName} color={color} size={small ? 14 : 18} />;
      if (!v.chip) return el;
      const bg = v.ink === "good" ? palette.goodBg : v.ink === "warning" ? palette.warningBg : v.ink === "critical" ? palette.criticalBg : palette.bgRaised;
      const d = small ? 20 : 28;
      return <View style={{ width: d, height: d, borderRadius: d / 2, backgroundColor: bg, alignItems: "center", justifyContent: "center" }}>{el}</View>;
    }
    case "marks":
      return <MarksLine marks={v.marks} />;
    case "sample": {
      const el = SAMPLES[v.id](v.arg, reducedMotion);
      return el ?? <HelpVisual v={v.fallback} small={small} reducedMotion={reducedMotion} />;
    }
    case "text":
      return <Text style={{ color: palette.text, fontFamily: fonts.semibold, fontSize: small ? 11 : 13, fontVariant: ["tabular-nums"] }}>{v.text}</Text>;
  }
}
