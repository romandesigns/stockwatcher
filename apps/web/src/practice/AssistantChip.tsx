import type { AssistantActivity } from "@stockwatcher/app-state";
import { Icon } from "@stockwatcher/chart-web";
import { cn, TOUCH_HIT } from "@stockwatcher/chart-web/ui";
import { useEffect, useState } from "react";
import { useApp } from "../state/store.ts";

/** How long after its last action the chip says Claude is trading. */
const ASSISTANT_SHOWN_MS = 3 * 60_000;

/** The activity still recent enough to show at `now`; a stamp from a fast clock counts as now. */
function currentActivity(a: AssistantActivity | null, now: number): AssistantActivity | null {
  return a && now - a.at < ASSISTANT_SHOWN_MS ? a : null;
}

/**
 * "Claude · MSAI  Follow": shown while Claude trades the practice market through the MCP (owner,
 * 2026-12-26: nothing on the page moved, because the chart was on another ticker). Follow loads
 * each ticker Claude trades into the selected chart; it is off until pressed and is this page's
 * own, so nobody's charts move unasked. A ticker picked by hand stays until Claude's next action.
 */
export function AssistantChip({ onPick, className }: { onPick: (symbol: string) => void; className?: string }) {
  const last = useApp((s) => s.assistant);
  const [follow, setFollow] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const active = currentActivity(last, now);
  // One timer to the moment the chip goes away; each new action moves it. (`now` may lag: a newer
  // action only reads as more recent.)
  useEffect(() => {
    if (!last) return;
    const id = setTimeout(() => setNow(Date.now()), Math.max(0, last.at + ASSISTANT_SHOWN_MS - Date.now()) + 50);
    return () => clearTimeout(id);
  }, [last]);
  useEffect(() => {
    if (follow && last && currentActivity(last, Date.now())) onPick(last.symbol);
  }, [follow, last, onPick]);
  if (!active) return null;
  return (
    <button
      type="button"
      aria-pressed={follow}
      aria-label={`Claude is trading ${active.symbol} in practice. Follow its charts`}
      onClick={() => setFollow((f) => !f)}
      className={cn(
        "relative inline-flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-full bg-card px-2.5 text-xs font-semibold text-muted-foreground outline-none transition-colors hover:bg-bg-row hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring aria-pressed:bg-bg-row aria-pressed:text-foreground pointer-coarse:h-9 [&_svg]:size-3.5",
        TOUCH_HIT,
        className,
      )}
    >
      <Icon name="chart" />
      <span>Claude · {active.symbol}</span>
      <span className="font-normal text-text-faint">{follow ? "Following" : "Follow"}</span>
    </button>
  );
}
