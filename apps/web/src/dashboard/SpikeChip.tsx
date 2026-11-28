import { Icon } from "@stockwatcher/chart-web";
import { cn, Tip } from "@stockwatcher/chart-web/ui";
import type { SpikeWarningView } from "@stockwatcher/shared";
import { Reveal } from "./Reveal.tsx";

/**
 * "Spiking: likely near the top, wait for a pullback" (owner, 2026-11-27, after POM and UFG;
 * packages/shared spikeWarning.ts, crates/server/src/alerts/spike.rs): the row's latest alert
 * fired far above where the stock traded a minute earlier: it was still sent (a warning, never a
 * hold, owner 2026-11-28) and the chip says to wait. The server can set or clear it on any notice of the row, so the chip
 * opens and closes by animating its width and opacity (Reveal), never pushing neighbours in a jump.
 *
 * A caution, so the warning status tint and the two-tone `spike` mark, never the accent
 * (60/30/10). Fills, never a border. The tooltip and the accessible name carry the whole sentence.
 * The full label needs room: under 30rem of row (phones, the Fold's cover screen, a squeezed
 * column) or a narrow log it says "Spiking".
 */
export function SpikeChip({ warning, className, container = "row" }: { warning: SpikeWarningView | null; className?: string; container?: "row" | "log" }) {
  return (
    <Reveal show={warning !== null} axis="x" as="span" className={cn("shrink-0", className)}>
      {warning && (
        <Tip label={warning.aria}>
          <span role="img" aria-label={warning.aria} data-testid="spike-chip" className="inline-flex items-center gap-1 rounded bg-warning-bg px-1.5 py-px font-sans text-[10px] font-medium whitespace-nowrap text-warning [&_svg]:size-3">
            <Icon name="spike" />
            {container === "row" ? (
              <>
                <span className="@[30rem]/row:hidden">{warning.short}</span>
                <span className="hidden @[30rem]/row:inline">{warning.label}</span>
              </>
            ) : (
              <>
                <span className="@2xl/log:hidden">{warning.short}</span>
                <span className="hidden @2xl/log:inline">{warning.label}</span>
              </>
            )}
          </span>
        </Tip>
      )}
    </Reveal>
  );
}
