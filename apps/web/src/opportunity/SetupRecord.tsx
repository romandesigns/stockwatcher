import { cn, Tip } from "@stockwatcher/chart-web/ui";
import { evidenceBar, evidenceText, netPct, VERDICT_LABEL, type SetupEvidence, type SetupVerdict } from "@stockwatcher/shared";

const VERDICT_TONE: Record<SetupVerdict, string> = { proven: "bg-good-bg text-good", unproven: "bg-secondary text-muted-foreground", losing: "bg-critical-bg text-critical" };

/** An alert kind's result after costs: the average trade, the verdict, and the likely range against zero (Scorecard, opportunity card). */
export function SetupRecord({ e }: { e: SetupEvidence }) {
  const bar = evidenceBar(e);
  return (
    <Tip label={evidenceText(e)}>
      <span tabIndex={0} aria-label={`${VERDICT_LABEL[e.verdict]}. ${evidenceText(e)}`} className="flex w-full cursor-default flex-col gap-1.5">
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="font-mono text-2xl font-semibold tabular-nums">{netPct(e.net_pct)}</span>
          <span className={cn("rounded-full px-2 py-0.5 text-[11px] font-medium", VERDICT_TONE[e.verdict])}>{VERDICT_LABEL[e.verdict]}</span>
        </span>
        {bar && (
          <span aria-hidden className="relative h-1.5 w-full max-w-48 rounded-full bg-foreground/10">
            <span className="absolute inset-y-0 rounded-full bg-muted-foreground/60" style={{ left: `${bar.low * 100}%`, width: `${Math.max(1, (bar.high - bar.low) * 100)}%` }} />
            <span className="absolute -inset-y-1 left-1/2 w-0.5 -translate-x-1/2 rounded-full bg-foreground" />
          </span>
        )}
        <span className="text-[11px] text-text-faint">
          per trade after costs · {e.trades} trades, {e.days} {e.days === 1 ? "day" : "days"}
        </span>
      </span>
    </Tip>
  );
}
