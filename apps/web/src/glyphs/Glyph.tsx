import { cn, Tip } from "@stockwatcher/chart-web/ui";
import { glyphAria, type GlyphInk, type GlyphPart, type GlyphSpec } from "@stockwatcher/shared";
import { memo, type CSSProperties } from "react";

// The web's renderer for @stockwatcher/shared glyphs.ts (owner, 2026-12-06, "visual, not numeric").
// The shape, cut points and value come from the shared spec; this only maps each palette role to
// its CSS token and draws the parts. The phone's twin is apps/mobile/src/glyphs/Glyph.tsx.

const INK: Record<Exclude<GlyphInk, "current">, string> = {
  text: "var(--text)",
  dim: "var(--text-dim)",
  faint: "var(--text-faint)",
  raised: "var(--bg-raised)",
  row: "var(--bg-row)",
  bg: "var(--bg)",
  accent: "var(--accent)",
  good: "var(--good)",
  critical: "var(--critical)",
  warning: "var(--warning)",
  flame: "var(--flame)",
};

/** A role as a CSS colour; `current` follows the host's text colour. */
export const inkColor = (ink: GlyphInk | undefined): string | undefined => (ink === undefined ? undefined : ink === "current" ? "currentColor" : INK[ink]);

const PULSE = "animate-pulse motion-reduce:animate-none";

function Part({ p }: { p: GlyphPart }) {
  // Paint through style: var() in an SVG presentation attribute is not reliable (chart-web Icon).
  const paint: CSSProperties = {};
  if ("fill" in p) paint.fill = inkColor(p.fill) ?? "none";
  else paint.fill = "none";
  if ("stroke" in p && p.stroke) paint.stroke = inkColor(p.stroke);
  const common = {
    style: paint,
    opacity: p.op,
    className: p.pulse ? PULSE : undefined,
    ...("sw" in p && p.sw ? { strokeWidth: p.sw } : {}),
    ...("cap" in p && p.cap ? { strokeLinecap: p.cap } : {}),
  };
  if (p.k === "rect") return <rect x={p.x} y={p.y} width={p.w} height={p.h} rx={p.rx} {...common} />;
  if (p.k === "circle")
    return (
      <circle
        cx={p.cx}
        cy={p.cy}
        r={p.r}
        {...common}
        strokeDasharray={p.dash ? `${p.dash[0]} ${p.dash[1]}` : undefined}
        transform={p.rot ? `rotate(${p.rot} ${p.cx} ${p.cy})` : undefined}
        // A ring's arc animates as it drains (CSS on stroke-dasharray); still with reduced motion.
        {...(p.dash ? { className: cn("transition-[stroke-dasharray] duration-300 ease-out motion-reduce:transition-none", p.pulse && PULSE) } : {})}
      />
    );
  return <path d={p.d} {...common} {...(p.join ? { strokeLinejoin: p.join } : {})} />;
}

/** The bare SVG of a glyph (no tooltip, no accessible name): for the values card's key column. */
export const GlyphSvg = memo(function GlyphSvg({ g, className, scale = 1 }: { g: GlyphSpec; className?: string; scale?: number }) {
  return (
    <svg viewBox={`0 0 ${g.vw} ${g.vh}`} width={g.w * scale} height={g.h * scale} className={cn("block shrink-0 overflow-visible", g.pulse && PULSE, className)} style={{ color: inkColor(g.ink) }} aria-hidden data-glyph={g.kind}>
      {g.parts.map((p, i) => (
        <Part key={i} p={p} />
      ))}
    </svg>
  );
});

/**
 * One glyph in a row: its value strong over its label on hover (the existing Tip), and its exact
 * value in the accessible name. `tip={false}` drops the tooltip where a parent already shows the
 * values (the values card).
 */
export const Glyph = memo(function Glyph({ g, className, tip = true, testId }: { g: GlyphSpec | null | undefined; className?: string; tip?: boolean; testId?: string }) {
  if (!g) return null;
  const el = (
    <span className={cn("inline-flex shrink-0 items-center", className)} role="img" aria-label={glyphAria(g)} data-testid={testId ?? `glyph-${g.kind}`}>
      <GlyphSvg g={g} />
    </span>
  );
  return tip ? <Tip label={<GlyphTip g={g} />}>{el}</Tip> : el;
});

/** The tooltip's body: the value leads (mono, strong), the label follows (dim). */
export function GlyphTip({ g }: { g: Pick<GlyphSpec, "value" | "label"> }) {
  return (
    <span className="flex flex-col gap-0.5 text-left">
      <b className="font-mono text-[12.5px] font-semibold">{g.value}</b>
      <span className="text-muted-foreground">{g.label}</span>
    </span>
  );
}
