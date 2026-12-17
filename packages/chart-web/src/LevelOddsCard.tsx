import type { OddsCard } from "@stockwatcher/chart-core";
import type { CSSProperties } from "react";
import { Icon } from "./Icon.tsx";
import { cn } from "./ui/utils.ts";

export interface LevelOddsCardProps {
  card: OddsCard;
  /** Absolute position inside the chart. */
  style?: CSSProperties;
  className?: string;
}

/**
 * A level's measured odds (chart-core levelOdds.ts `oddsCard`), opened by hovering or tapping
 * its tag: two bars (this level, a random line) so the comparison reads at a glance, the exact
 * figures in one line under them, and the caveat that they are history, not a forecast. Raised
 * surface, no border; the bar of the level itself in the text tone, the random line's dimmer
 * (no accent: a fact to read, not an action).
 */
export function LevelOddsCard({ card, style, className }: LevelOddsCardProps) {
  return (
    <section
      role="note"
      aria-label={`${card.title} odds`}
      style={style}
      className={cn("pointer-events-none flex w-60 flex-col gap-2 rounded-xl bg-card p-3 text-card-foreground shadow-lg transition-[opacity,translate] duration-150 starting:-translate-y-1 starting:opacity-0", className)}
    >
      <div className="flex items-center gap-1.5">
        {card.glyph && <Icon def={card.glyph} className={cn("size-4 shrink-0", card.title.startsWith("LULD") ? "text-warning" : "text-foreground")} />}
        <h2 className="m-0 truncate text-xs font-medium">{card.title}</h2>
        <span className="ml-auto font-mono text-[11px] tabular-nums text-muted-foreground">{card.price}</span>
      </div>
      {card.bars.length > 0 && (
        <div className="flex flex-col gap-1">
          {card.bars.map((b, i) => (
            <div key={b.label} className="grid grid-cols-[6.5rem_1fr_2.25rem] items-center gap-1.5 text-[11px]">
              <span className={i === 0 ? "text-foreground" : "text-muted-foreground"}>{b.label}</span>
              <span className="h-1.5 overflow-hidden rounded-full bg-bg-row">
                <span className={cn("block h-full rounded-full", i === 0 ? "bg-foreground/80" : "bg-muted-foreground/45")} style={{ width: `${Math.max(2, Math.min(100, b.pct))}%` }} />
              </span>
              <span className="text-right font-mono tabular-nums text-muted-foreground">{Math.round(b.pct)}%</span>
            </div>
          ))}
        </div>
      )}
      <p className="m-0 text-[11px] leading-snug text-muted-foreground">{card.line}</p>
      <p className="m-0 text-[10px] leading-snug text-text-faint">{card.note}</p>
    </section>
  );
}
