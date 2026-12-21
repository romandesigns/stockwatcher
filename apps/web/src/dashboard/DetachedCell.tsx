import { Icon } from "@stockwatcher/chart-web";
import { Button } from "@stockwatcher/chart-web/ui";

/**
 * A chart's place on the dashboard while it is out in its own window (owner, 2026-12-21). The cell
 * keeps its place, so the grid never reflows around a gap or leaves an orphan, and the chart comes
 * back to the same spot. Quiet: the card's own surface, dimmed text, the two neutral buttons (no
 * accent: the dashboard's focal point stays the charts still on it). Its contents wrap and centre in
 * whatever the cell gets, from a phone's stacked row to a wide grid quarter.
 */
export function DetachedCell({ index, symbol, onShow, onBringBack }: { index: number; symbol: string; onShow: () => void; onBringBack: () => void }) {
  return (
    <section
      aria-label={`Chart ${index + 1}: ${symbol}, open in another window`}
      data-chart-cell=""
      className="flex min-h-0 min-w-0 flex-1 flex-col items-center justify-center gap-3 rounded-xl bg-card p-4 text-center animate-panel-in motion-reduce:animate-none"
    >
      <span className="inline-grid size-10 place-items-center rounded-full bg-bg-row text-muted-foreground [&_svg]:size-5">
        <Icon name="popOut" />
      </span>
      <div className="flex flex-col gap-0.5">
        <p className="m-0 text-sm font-medium">Open in another window</p>
        <p className="m-0 text-xs text-text-faint">
          <span className="font-mono">{symbol}</span> · chart {index + 1}
        </p>
      </div>
      <div className="flex flex-wrap items-center justify-center gap-2">
        <Button variant="secondary" size="sm" onClick={onShow}>
          Show window
        </Button>
        <Button variant="secondary" size="sm" onClick={onBringBack}>
          <Icon name="popIn" />
          Bring back
        </Button>
      </div>
    </section>
  );
}
