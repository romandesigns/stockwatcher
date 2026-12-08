import { AccountBadge, Icon } from "@stockwatcher/chart-web";
import { cn } from "@stockwatcher/chart-web/ui";
import { confidenceView, HELP_GAUGE, HELP_SPARK, helpSampleFlame, helpSampleValues, quoteWarningView, spikeWarningView, spreadView, type HelpSampleId, type HelpVisual as Visual } from "@stockwatcher/shared";
import type { IconName } from "@stockwatcher/chart-core";
import type { ReactNode } from "react";
import { AlertCountChipView } from "../dashboard/AlertCountChip.tsx";
import { ConfidenceChip } from "../dashboard/ConfidenceChip.tsx";
import { NoQuoteChip } from "../dashboard/NoQuoteChip.tsx";
import { PressureGauge } from "../dashboard/PressureGauge.tsx";
import { Flame, MarksLine, RowLine } from "../dashboard/RowMarks.tsx";
import { SpikeChip } from "../dashboard/SpikeChip.tsx";
import { SpreadChip } from "../dashboard/SpreadChip.tsx";
import { GlyphSvg, inkColor } from "../glyphs/Glyph.tsx";
import { ValueList } from "../glyphs/ValuesCard.tsx";
import { Badge } from "../nav/MainNav.tsx";

// The Help page draws every item with the app's own renderers (owner, 2026-12-07: "the real
// rendered icon or glyph ... so the help never drifts from the UI"): a shared glyph spec through
// GlyphSvg, an icon through chart-web's Icon, a marks line through the rows' MarksLine, and the
// chips, gauge, sparkline and values list through the very components the panels use. Sample
// tiles are not `row` containers (inline-size containment would give them no width), so the
// chips show their short, narrow-row labels.

/** The live component for a sample id (the phone keeps its own map: apps/mobile src/help). */
const SAMPLES: Record<HelpSampleId, (arg: string | undefined) => ReactNode> = {
  confidenceChip: () => <ConfidenceChip confidence={confidenceView("high")} />,
  spreadChip: (arg) => <SpreadChip spread={spreadView(Number(arg ?? 42))} />,
  noQuoteChip: () => <NoQuoteChip warning={quoteWarningView(true)} />,
  spikeChip: () => <SpikeChip warning={spikeWarningView(true)} />,
  alertCountChip: () => <AlertCountChipView chip={{ count: 12, label: "12 alerts · 10:37", aria: "12 alerts today, the latest at 10:37" }} />,
  haltGauge: (arg) => {
    const g = HELP_GAUGE[arg ?? "bull"] ?? HELP_GAUGE.bull!;
    return (
      <span className="block w-10">
        <PressureGauge value={g.value} side={g.side} halted={g.halted} label={g.label} compact />
      </span>
    );
  },
  sparkline: () => <RowLine line={HELP_SPARK.line} tail={HELP_SPARK.tail} trigger={HELP_SPARK.trigger} w={72} h={26} tone="text-good" />,
  flame: () => <Flame flame={helpSampleFlame()} />,
  values: () => (
    <span className="block w-52 rounded-lg bg-popover px-2 py-1 text-left shadow-sm">
      <ValueList lines={helpSampleValues()} />
    </span>
  ),
  navBadge: (arg) => (
    <span className="relative inline-flex size-6 items-center justify-center text-muted-foreground [&_svg]:size-4">
      <Icon name="bell" />
      <Badge n={Number(arg ?? 3)} className="-top-1 -right-1.5" />
    </span>
  ),
  accountBadge: () => <AccountBadge state={null} />,
};

/** One help visual, drawn by the app's own renderer. `size` scales glyphs and icons. */
export function HelpVisual({ v, size = "md" }: { v: Visual; size?: "sm" | "md" }) {
  const scale = size === "md" ? 1.5 : 1.15;
  switch (v.t) {
    case "glyph":
      // Tiles are 6rem and state keys 3.75rem: a wide glyph (the Δ bar) scales down to fit.
      return <GlyphSvg g={v.g} scale={Math.min(scale, (size === "md" ? 76 : 58) / v.g.w)} />;
    case "icon": {
      const px = size === "md" ? 18 : 14;
      const el = (
        <span className="inline-flex" style={{ color: inkColor(v.ink) }}>
          <Icon name={v.name as IconName} width={px} height={px} />
        </span>
      );
      if (!v.chip) return el;
      const tint = v.ink === "good" ? "bg-good-bg" : v.ink === "warning" ? "bg-warning-bg" : v.ink === "critical" ? "bg-critical-bg" : "bg-bg-raised";
      return <span className={cn("inline-grid shrink-0 place-items-center rounded-full", size === "md" ? "size-7" : "size-5", tint)}>{el}</span>;
    }
    case "marks":
      return <MarksLine marks={v.marks} className="flex-nowrap" />;
    case "sample":
      return <>{SAMPLES[v.id](v.arg)}</>;
    case "text":
      return <span className={cn("font-mono font-semibold whitespace-nowrap text-foreground tabular-nums", size === "md" ? "text-[13px]" : "text-[11px]")}>{v.text}</span>;
  }
}
