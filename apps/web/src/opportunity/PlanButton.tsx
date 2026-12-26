import { Icon } from "@stockwatcher/chart-web";
import { cn, Tip, TOUCH_HIT } from "@stockwatcher/chart-web/ui";
import type { OpportunityAlert } from "@stockwatcher/shared";
import { openOpportunity } from "./store.ts";

/** Opens the opportunity card for an alert. Beside its row, never in it (a button cannot hold a button). */
export function PlanButton({ from, className }: { from: () => OpportunityAlert | null; className?: string }) {
  return (
    <Tip label="Record and trade plan">
      <button
        type="button"
        aria-label="Record and trade plan"
        aria-haspopup="dialog"
        onClick={(e) => {
          e.stopPropagation();
          openOpportunity(from());
        }}
        onPointerDown={(e) => e.stopPropagation()}
        className={cn("relative inline-grid size-7 shrink-0 place-items-center rounded-md text-text-faint outline-none transition-colors duration-150 hover:bg-bg-raised hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none [&_svg]:size-3.5", TOUCH_HIT, className)}
      >
        <Icon name="trade" />
      </button>
    </Tip>
  );
}
