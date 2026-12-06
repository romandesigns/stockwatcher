import { Icon } from "@stockwatcher/chart-web";
import { Dialog, DialogContent, DialogTitle, Popover, PopoverContent, cn } from "@stockwatcher/chart-web/ui";
import { createPressHold, type ValueLine } from "@stockwatcher/shared";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import { copyTicker } from "../lib/useTickerPress.ts";
import { GlyphSvg, inkColor } from "./Glyph.tsx";
import { createHoverCard } from "./hoverCard.ts";

// The row's exact values, one step away (owner, 2026-12-06, "visual, not numeric", decision 3):
// on a desktop, hovering the row's TICKER (or keyboard focus on the row) opens the values card
// beside it; on touch, a tap still loads the chart and press-and-hold opens the same values as a
// sheet, with Copy ticker inside it (the old tap-then-hold copy moved there). Every panel row uses
// this one component, fed by its panel's shared mapping (packages/shared rowGlyphs.ts).
//
// The touch sheet is the app's Dialog, which the owner keeps centred at every size (2026-11-07,
// dialog.tsx), not the canvas's bottom sheet.

/** How long the pointer rests on the ticker before the card opens, and lingers after it leaves. */
const OPEN_MS = 300;
const CLOSE_MS = 160;

/** The values list: glyph key, value (mono, strong) over its label (dim). */
export function ValueList({ lines }: { lines: readonly ValueLine[] }) {
  return (
    <dl className="m-0 flex flex-col gap-0.5" data-testid="values-list">
      {lines.map((l, i) => (
        <div key={i} className="grid grid-cols-[3.75rem_minmax(0,1fr)] items-center gap-x-2 py-1">
          <dt className="row-span-2 flex items-center justify-center gap-1 text-muted-foreground" aria-hidden>
            {l.icon && (
              <span className="inline-flex" style={{ color: inkColor(l.icon.ink) }}>
                <Icon name={l.icon.name as "flame"} width={14} height={14} />
              </span>
            )}
            {l.glyph && <GlyphSvg g={l.glyph} />}
          </dt>
          <dd className="m-0 truncate font-mono text-[12.5px] font-semibold text-foreground tabular-nums">{l.value}</dd>
          <dd className="m-0 -mt-0.5 text-[11px] leading-snug text-muted-foreground">{l.label}</dd>
        </div>
      ))}
    </dl>
  );
}

function Card({ symbol, subtitle, lines, onOpen, onClose }: { symbol: string; subtitle?: string; lines: readonly ValueLine[]; onOpen: () => void; onClose: () => void }) {
  return (
    <div className="flex flex-col gap-1.5" data-testid="values-card">
      <div className="flex items-baseline gap-2">
        <span className="font-mono text-sm font-semibold">{symbol}</span>
        {subtitle && <span className="truncate text-xs text-muted-foreground">{subtitle}</span>}
      </div>
      <ValueList lines={lines} />
      <div className="mt-1 flex gap-1.5">
        <button
          type="button"
          onClick={() => {
            copyTicker(symbol);
            onClose();
          }}
          className="min-h-9 flex-1 rounded-lg bg-bg-row text-xs text-foreground outline-none transition-colors duration-150 hover:bg-background focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11 motion-reduce:transition-none"
        >
          Copy ticker
        </button>
        <button
          type="button"
          onClick={() => {
            onClose();
            onOpen();
          }}
          className="min-h-9 flex-1 rounded-lg bg-primary text-xs font-semibold text-primary-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11"
        >
          Open chart
        </button>
      </div>
    </div>
  );
}

export interface RowValues {
  /** Spread on the row's button: tap / press-and-hold / focus. */
  row: {
    onPointerDown: (e: PointerEvent) => void;
    onPointerUp: (e: PointerEvent) => void;
    onPointerCancel: () => void;
    onPointerLeave: (e: PointerEvent) => void;
    onClick: (e: MouseEvent) => void;
    onContextMenu: (e: MouseEvent) => void;
    onFocus: (e: FocusEvent<HTMLElement>) => void;
    onBlur: (e: FocusEvent<HTMLElement>) => void;
  };
  /** Spread on the ticker: hovering it opens the card. */
  ticker: { ref: (el: HTMLElement | null) => void; onPointerEnter: (e: PointerEvent) => void; onPointerLeave: (e: PointerEvent) => void; "data-values-ticker": true };
  /** The card and the sheet: render once inside the row's list item (outside the button). */
  overlay: ReactNode;
}

/**
 * A panel row's values: `lines` in row order (rowGlyphs.ts), `onTap` loads the chart. `title`
 * is the card's subtitle ("Buying burst · Breaking out").
 */
export function useRowValues(symbol: string, onTap: () => void, lines: readonly ValueLine[], title?: string): RowValues {
  const [card, setCard] = useState(false);
  const [sheet, setSheet] = useState(false);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const popupId = useId();
  const latest = useRef(onTap);
  useLayoutEffect(() => {
    latest.current = onTap;
  });
  // The open/close rules live in hoverCard.ts (tested there).
  const hc = useMemo(() => createHoverCard({ set: setCard, openMs: OPEN_MS, closeMs: CLOSE_MS }), []);
  useLayoutEffect(() => () => hc.dispose(), [hc]);
  // While a hover card is open, every pointer move and every scroll decides (hoverCard.ts).
  useEffect(() => {
    if (!card || !hc.byHover) return;
    const onMove = (e: globalThis.PointerEvent) => {
      if (e.pointerType !== "mouse") return;
      const t = e.target instanceof Element ? e.target : null;
      hc.move(!!t && ((anchor !== null && anchor.contains(t)) || t.closest(`[data-values-popup="${popupId}"]`) !== null));
    };
    const onScroll = () => hc.scroll();
    document.addEventListener("pointermove", onMove, { passive: true });
    window.addEventListener("scroll", onScroll, { capture: true, passive: true });
    return () => {
      document.removeEventListener("pointermove", onMove);
      window.removeEventListener("scroll", onScroll, { capture: true });
    };
  }, [card, anchor, popupId, hc]);
  const ph = useMemo(() => createPressHold({ onTap: () => latest.current(), onHold: () => setSheet(true) }), []);
  useLayoutEffect(() => () => ph.cancel(), [ph]);
  const touch = useRef(false);
  const row: RowValues["row"] = {
    onPointerDown: (e) => {
      touch.current = e.pointerType !== "mouse";
      if (e.button !== 0) return;
      if (touch.current) ph.down();
    },
    onPointerUp: () => {
      if (touch.current) ph.up();
    },
    onPointerCancel: () => ph.cancel(),
    onPointerLeave: (e) => {
      // A finger lifting off fires pointerleave after pointerup with no button held: not a cancel.
      if (e.buttons !== 0) ph.cancel();
    },
    // A mouse click or a keyboard "click" acts here; a touch acted on release (the recognizer).
    onClick: (e) => {
      if (e.detail === 0 || !touch.current) latest.current();
    },
    onContextMenu: (e) => {
      if (touch.current) e.preventDefault();
    },
    onFocus: (e) => {
      if (e.currentTarget.matches(":focus-visible")) hc.focus();
    },
    onBlur: () => hc.blur(),
  };
  const ticker: RowValues["ticker"] = {
    ref: setAnchor,
    onPointerEnter: (e) => {
      if (e.pointerType === "mouse") hc.enter();
    },
    onPointerLeave: (e) => {
      if (e.pointerType === "mouse") hc.leave();
    },
    "data-values-ticker": true,
  };
  const overlay = (
    <>
      <Popover open={card && anchor !== null} onOpenChange={(o) => !o && hc.close()}>
        <PopoverContent
          anchor={anchor}
          side="right"
          align="start"
          collisionPadding={8}
          initialFocus={false}
          finalFocus={false}
          className={cn("w-72 bg-bg-raised")}
          data-values-popup={popupId}
          onPointerEnter={() => hc.move(true)}
          onPointerLeave={() => hc.leave()}
        >
          <Card symbol={symbol} subtitle={title} lines={lines} onOpen={() => latest.current()} onClose={() => hc.close()} />
        </PopoverContent>
      </Popover>
      <Dialog open={sheet} onOpenChange={setSheet}>
        <DialogContent className="max-w-sm bg-bg-raised p-3">
          <DialogTitle>{symbol} values</DialogTitle>
          <Card symbol={symbol} subtitle={title} lines={lines} onOpen={() => latest.current()} onClose={() => setSheet(false)} />
        </DialogContent>
      </Dialog>
    </>
  );
  return { row, ticker, overlay };
}
