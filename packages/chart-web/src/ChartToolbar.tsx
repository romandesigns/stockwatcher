import {
  canAddIndicator,
  DEFAULT_CHART_THEME,
  INDICATOR_GLYPHS,
  indicatorInfo,
  MAX_OVERLAYS,
  MAX_PANES,
  DRAWING_KINDS,
  DRAWING_LABELS,
  formatPrice,
  formatSize,
  INDICATOR_PLACEMENT,
  INDICATOR_PRESETS,
  indicatorLabel,
  indicatorMenuColor,
  replaceIndicator,
  toggleIndicator,
  unrealizedPnl,
  type BrokerId,
  type DrawingKind,
  type ChartTheme,
  type IndicatorColorActions,
  type IndicatorSpec,
  type PaperPosition,
  type Timeframe,
  type ChartLayers,
  type LayerId,
  type FillMark,
} from "@stockwatcher/chart-core";
import { useState, type ReactNode } from "react";
import { LayersMenu } from "./ContextMenus.tsx";
import { IndicatorSettingsDialog } from "./IndicatorSettingsDialog.tsx";
import { glyphDef, Icon } from "./Icon.tsx";
import { TimeframeSelector } from "./TimeframeSelector.tsx";
import { TimeframeWheel } from "./TimeframeWheel.tsx";
import { Tip } from "./ui/tooltip.tsx";
import { Button } from "./ui/button.tsx";
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuGroup, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger } from "./ui/dropdown-menu.tsx";
import { ToggleGroup, ToggleGroupItem } from "./ui/toggle-group.tsx";
import { cn } from "./ui/utils.ts";

/** The drawing tools' icons: chart-core's shared duotone definitions (icons.ts), the same marks the phone draws. */
export const TOOL_ICONS: Readonly<Record<DrawingKind | "cursor", ReactNode>> = Object.fromEntries(
  (["cursor", ...DRAWING_KINDS, "measure"] as const).map((k) => [k, <Icon key={k} name={k} />]),
) as Record<DrawingKind | "cursor", ReactNode>;

const DEFAULT_SERIES = [DEFAULT_CHART_THEME.series1, DEFAULT_CHART_THEME.series2, DEFAULT_CHART_THEME.series3] as const;

/**
 * The active drawing tool turns its icon accent (accent primary + accent-soft
 * secondary, both from currentColor), the cursor included: the owner's rule
 * that every active item's icon shows its accent duotone (2026-10-18; the
 * cursor used to stay neutral). The segmented variant now does the same for
 * every segmented control; this stays for the toolbars' explicit intent.
 */
export const ARMED = "aria-pressed:text-primary";

/** A drawing tool's tooltip: its name, and its key where it has one. */
export function toolTip(k: DrawingKind | "cursor"): string {
  if (k === "cursor") return "Cursor (Esc)";
  if (k === "long") return "Long position (L)";
  if (k === "short") return "Short position (S)";
  if (k === "measure") return "Measure (or Shift+drag)";
  return DRAWING_LABELS[k];
}

export interface ChartToolbarProps {
  /** Active drawing tool; null is the cursor (pan, inspect, select). */
  tool: DrawingKind | null;
  onToolChange: (tool: DrawingKind | null) => void;
  indicators: readonly IndicatorSpec[];
  onIndicatorsChange: (specs: IndicatorSpec[]) => void;
  /**
   * Indicator line colours are global (owner, 2026-11-07): the app store's indicatorColorActions,
   * so a colour picked here recolours that line on every chart and device. Absent: a colour is
   * written onto this chart's own spec, as before.
   */
  indicatorColorActions?: IndicatorColorActions;
  /** The chart's indicator colours (theme series1..3), so the menu's icons match the lines. */
  seriesColors?: readonly string[];
  /** The chart's theme, for each indicator's default colours in its settings (default chart-core's). */
  theme?: ChartTheme;
  /** The server computes the MACD styles (`indicators.macd.v2`): the MACD settings offer them. */
  macdStyles?: boolean;
  /** Show the drawing tools and delete in this row (default true). CandleChart turns this off and floats them in a DrawingToolbox instead. */
  drawingTools?: boolean;
  /** A drawing is selected, so Delete applies to it. */
  canDelete: boolean;
  onDelete: () => void;
  /** Simulated trading summary, the trade list and the ticket button; absent hides them. */
  trading?: { position: PaperPosition | null; last: number | null; onTrade: () => void; fills?: readonly FillMark[]; realized?: number; broker?: BrokerId } | null;
  /** The context layers switch (halts, LULD, key levels, fills); absent hides the Levels menu. */
  layers?: ChartLayers;
  /** Which layers the menu lists (default all). */
  layerIds?: readonly LayerId[];
  onLayersChange?: (l: ChartLayers) => void;
  /** The floating drawing tools: shown or hidden, and the switch (absent hides the switch). */
  toolsVisible?: boolean;
  onToolsVisibleChange?: (visible: boolean) => void;
  /** Shown at the left of the row (CandleChart puts the inspected candle's readout here). */
  start?: ReactNode;
  /** The candle timeframe, shown at the left of the row (absent hides it). */
  timeframe?: Timeframe;
  onTimeframeChange?: (tf: Timeframe) => void;
  /** How the timeframe is picked: four segments (default), or the compact scroll wheel where a row has no room (multi-chart cells). */
  timeframeControl?: "segments" | "wheel";
  className?: string;
}

/**
 * The chart's own toolbar: drawing tools, the indicator menu, delete, and
 * (with trading) the simulated position and a Trade button. Part of the
 * chart package, so every screen that shows a chart gets the same tools.
 * One compact row; selection is a raised segment, and the accent is spent
 * only on the Trade button (the primary action).
 */
export function ChartToolbar({ tool, onToolChange, indicators, onIndicatorsChange, indicatorColorActions, seriesColors, theme = DEFAULT_CHART_THEME, macdStyles = false, drawingTools = true, canDelete, onDelete, trading, layers, layerIds, onLayersChange, toolsVisible, onToolsVisibleChange, timeframe, onTimeframeChange, timeframeControl = "segments", start, className }: ChartToolbarProps) {
  const pos = trading?.position && trading.position.qty !== 0 ? trading.position : null;
  const pnl = pos && trading?.last !== null && trading?.last !== undefined ? unrealizedPnl(pos, trading.last) : null;
  return (
    <div className={cn("flex flex-wrap items-center gap-1.5", className)}>
      {drawingTools && (
      <>
      <ToggleGroup aria-label="Drawing tool" size="sm" spacing={0.5} variant="segmented" value={[tool ?? "cursor"]} onValueChange={(v) => v[0] && onToolChange(v[0] === "cursor" ? null : (v[0] as DrawingKind))}>
        {(["cursor", ...DRAWING_KINDS] as const).map((k) => (
          <Tip key={k} label={toolTip(k)}>
            <ToggleGroupItem value={k} aria-label={k === "cursor" ? "Cursor" : DRAWING_LABELS[k]} className={cn("w-7 px-0 [&_svg]:size-3.5", ARMED)}>
              {TOOL_ICONS[k]}
            </ToggleGroupItem>
          </Tip>
        ))}
      </ToggleGroup>
      <Tip label="Delete selected drawing (Del)">
        <Button variant="ghost" size="icon" className="size-7 rounded-md text-muted-foreground [&_svg]:size-3.5" aria-label="Delete selected drawing" disabled={!canDelete} onClick={onDelete}>
          <Icon name="trash" />
        </Button>
      </Tip>
      </>
      )}
      {/* The heading keeps its whole width (ticker, price, change, star): when the row is too
          narrow (a quarter of a laptop screen with four charts) the tools wrap onto a second line
          instead of clipping the change and hiding the star (owner, 2026-10-31). On touch it is
          44 px tall so the ticker's touch area is not cut. */}
      {start && <div className="min-w-fit flex-1 pointer-coarse:flex pointer-coarse:min-h-11 pointer-coarse:items-center">{start}</div>}
      {/* The position sits beside the tools, not inside their one-line group: in a narrow cell
          (four practice charts on a laptop) it wraps onto its own line instead of pushing the
          Trade button past the chart's edge. */}
      {pos && (
        <Tip label={trading?.broker === "alpaca_paper" ? "Alpaca paper position and unrealized P&L" : "Simulated position and unrealized P&L"}>
          <span className="ml-auto whitespace-nowrap font-mono text-[11px] text-muted-foreground tabular-nums">
            {pos.qty > 0 ? "+" : ""}
            {formatSize(pos.qty)} @ {formatPrice(pos.avgPrice)}
            {pnl !== null && <span className={cn("ml-1.5", pnl >= 0 ? "text-good" : "text-critical")}>{`${pnl >= 0 ? "+" : "−"}$${Math.abs(pnl).toFixed(2)}`}</span>}
          </span>
        </Tip>
      )}
      {/* One group on the right, kept on one line: timeframes, drawing tools, indicators, levels, Trade. */}
      <div className="ml-auto flex flex-nowrap items-center gap-1.5">
        {timeframe && onTimeframeChange && (
          <>
            {timeframeControl === "wheel" ? <TimeframeWheel value={timeframe} onChange={onTimeframeChange} /> : <TimeframeSelector value={timeframe} onValueChange={onTimeframeChange} />}
            {/* Owner-requested divider between the timeframes and the chart icons: a soft bar in a surface tone, not a hard line. */}
            <span aria-hidden="true" className="mx-1.5 h-5 w-px shrink-0 rounded-full bg-bg-raised" />
          </>
        )}
        {onToolsVisibleChange && (
          <Tip label={toolsVisible ? "Hide drawing tools" : "Show drawing tools"}>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Drawing tools"
              aria-pressed={!!toolsVisible}
              onClick={() => onToolsVisibleChange(!toolsVisible)}
              className={cn("size-7 rounded-md [&_svg]:size-3.5", toolsVisible ? "bg-bg-raised text-foreground hover:bg-bg-raised" : "text-muted-foreground")}
            >
              <Icon name="pencil" />
            </Button>
          </Tip>
        )}
        {/* No Chart button here: the chart settings live in the Settings dialog's Chart tab (owner, 2026-10-18). */}
        <IndicatorMenu indicators={indicators} onChange={onIndicatorsChange} colorActions={indicatorColorActions} seriesColors={seriesColors ?? DEFAULT_SERIES} theme={theme} macdStyles={macdStyles} />
        {layers && onLayersChange && <LayersMenu layers={layers} ids={layerIds} onChange={onLayersChange} />}
        {trading && (
          <>
            <Tip label={trading.broker === "alpaca_paper" ? "Order to your Alpaca paper account" : "Simulated order (fills against the tape)"}>
              <Button size="icon" aria-label={trading.broker === "alpaca_paper" ? "Trade (Alpaca paper order)" : "Trade (simulated order)"} className="ml-0.5 size-7 rounded-md [&_svg]:size-4" onClick={trading.onTrade}>
                <Icon name="trade" />
              </Button>
            </Tip>
          </>
        )}
      </div>
    </div>
  );
}

/** An indicator's glyph (shared with the phone through chart-core), both tones tinted with its line colour. */
function Glyph({ kind, color }: { kind: IndicatorSpec["kind"]; color: string }) {
  return <Icon def={glyphDef(INDICATOR_GLYPHS[kind])} color={color} />;
}

/**
 * The indicator menu. Each row: the glyph on a tile, tinted with the colour
 * its line has (or will get) on the chart, so the menu doubles as the
 * legend's key; the name with its settings in a muted chip; one line on
 * what it measures; and the accent check when on. Section headers count
 * against the caps (3 on the chart, 2 below), and a full section says so
 * on its rows instead of just greying them out.
 */
function IndicatorMenu({ indicators, onChange, colorActions, seriesColors, theme, macdStyles }: { indicators: readonly IndicatorSpec[]; onChange: (s: IndicatorSpec[]) => void; colorActions?: IndicatorColorActions; seriesColors: readonly string[]; theme: ChartTheme; macdStyles: boolean }) {
  const on = new Set(indicators.map((s) => s.id));
  // The indicator whose settings are open (by id): a dialog beside the menu, so it outlives the menu closing.
  const [editing, setEditing] = useState<string | null>(null);
  const edited = indicators.find((s) => s.id === editing) ?? null;
  const slotOf = (s: IndicatorSpec) => (INDICATOR_PLACEMENT[s.kind] === "pane" ? 0 : Math.max(0, active("overlay").findIndex((x) => x.id === s.id)));
  const active = (placement: "overlay" | "pane") => indicators.filter((s) => INDICATOR_PLACEMENT[s.kind] === placement);
  const group = (placement: "overlay" | "pane") => INDICATOR_PRESETS.filter((p) => INDICATOR_PLACEMENT[p.kind] === placement);
  // An overlay's colour is its position among the active overlays (the next free slot when off);
  // an oscillator's main line always uses the first slot.
  const colorOf = (p: IndicatorSpec) => {
    if (INDICATOR_PLACEMENT[p.kind] === "pane") return seriesColors[0]!;
    const list = active("overlay");
    const i = list.findIndex((s) => s.id === p.id);
    return seriesColors[(i >= 0 ? i : list.length) % seriesColors.length]!;
  };
  const item = (p: IndicatorSpec) => {
    const checked = on.has(p.id);
    const allowed = canAddIndicator(indicators, p);
    // An indicator that is on shows its own settings (a MACD style, picked colours), not the preset's.
    const spec = indicators.find((s) => s.id === p.id) ?? p;
    const info = indicatorInfo(spec);
    return (
      <div key={p.id} className="flex items-center gap-0.5">
        <DropdownMenuCheckboxItem checked={checked} disabled={!allowed} onCheckedChange={() => onChange(toggleIndicator(indicators, p))} closeOnClick={false} className="min-w-0 flex-1 gap-2.5 py-1.5 pr-9">
          <span className={cn("grid size-8 shrink-0 place-items-center rounded-lg", checked ? "bg-bg-raised" : "bg-bg-row")}>
            <Glyph kind={p.kind} color={checked ? indicatorMenuColor(spec, colorOf(p)) : "var(--color-muted-foreground)"} />
          </span>
          <span className="flex min-w-0 flex-col gap-0.5">
            <span className="flex items-center gap-1.5">
              <span className={cn("text-[13px] font-medium", checked ? "text-foreground" : "text-foreground/90")}>{info.name}</span>
              {info.params && <span className="rounded bg-bg-row px-1 font-mono text-[10px] text-muted-foreground">{info.params}</span>}
            </span>
            <span className="truncate text-[11px] text-text-faint">{allowed ? info.description : "Section full: turn one off first"}</span>
          </span>
        </DropdownMenuCheckboxItem>
        {checked && (
          <DropdownMenuItem aria-label={`${indicatorLabel(spec)} settings`} onClick={() => setEditing(p.id)} className="size-9 shrink-0 justify-center p-0 text-muted-foreground [&_svg]:size-3.5">
            <Icon name="settings" />
          </DropdownMenuItem>
        )}
      </div>
    );
  };
  const header = (label: string, used: number, cap: number) => (
    <DropdownMenuLabel className="flex items-center justify-between px-1.5 pt-1.5 pb-1 text-[11px] font-medium text-muted-foreground">
      <span>{label}</span>
      <span className={cn("font-mono tabular-nums", used >= cap ? "text-foreground" : "text-text-faint")}>
        {used}/{cap}
      </span>
    </DropdownMenuLabel>
  );
  return (
    <>
      <DropdownMenu>
        <Tip label="Indicators">
          <DropdownMenuTrigger
            aria-label={indicators.length ? `Indicators, ${indicators.length} on` : "Indicators"}
            render={<Button variant="ghost" size="sm" className="h-7 min-w-7 gap-1 rounded-md px-1.5 text-xs text-muted-foreground [&_svg]:size-3.5" />}
          >
            <Icon name="indicators" />
            {indicators.length ? <span className="font-mono text-[11px] text-foreground">{indicators.length}</span> : null}
          </DropdownMenuTrigger>
        </Tip>
        <DropdownMenuContent align="end" aria-label="Indicators" className="w-80 p-1.5">
          <DropdownMenuGroup>
            {header("On the chart", active("overlay").length, MAX_OVERLAYS)}
            {group("overlay").map(item)}
          </DropdownMenuGroup>
          <DropdownMenuSeparator />
          <DropdownMenuGroup>
            {header("Below the chart", active("pane").length, MAX_PANES)}
            {group("pane").map(item)}
          </DropdownMenuGroup>
          {indicators.length > 0 && (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuItem onClick={() => onChange([])} className="justify-center text-xs text-muted-foreground">
                Turn all off
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
      <IndicatorSettingsDialog spec={edited} colorSlot={edited ? slotOf(edited) : 0} theme={theme} macdStyles={macdStyles} onChange={(next) => onChange(replaceIndicator(indicators, next))} onColor={colorActions?.set} onResetColors={colorActions?.reset} onClose={() => setEditing(null)} />
    </>
  );
}
