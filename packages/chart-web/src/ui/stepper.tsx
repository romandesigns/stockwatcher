import { Button } from "./button.tsx";
import { cn } from "./utils.ts";

// A number changed by two buttons, for settings with a handful of sensible values. The caller owns
// the steps, so each press lands on a useful one. The value sits in its own recessed box, which is
// what says it can be changed; no border (owner rule).

export interface StepperProps {
  label: string;
  /** The value as shown ("−5%", "Off"). */
  value: string;
  onStep: (by: 1 | -1) => void;
  /** No value below / above. */
  first?: boolean;
  last?: boolean;
  className?: string;
}

export function Stepper({ label, value, onStep, first = false, last = false, className }: StepperProps) {
  const press = (by: 1 | -1, off: boolean, name: string, sign: string) => (
    // aria-disabled, not disabled: the button keeps the focus when its last press reaches the end.
    <Button type="button" variant="ghost" size="icon" aria-label={`${name}: ${label}`} aria-disabled={off || undefined} className="size-9 text-lg text-muted-foreground aria-disabled:opacity-30 pointer-coarse:size-11" onClick={() => !off && onStep(by)}>
      <span aria-hidden>{sign}</span>
    </Button>
  );
  return (
    <div role="group" aria-label={label} className={cn("flex shrink-0 items-center rounded-lg bg-background", className)}>
      {press(-1, first, "Less", "−")}
      <output className="min-w-12 text-center text-sm font-semibold tabular-nums">{value}</output>
      {press(1, last, "More", "+")}
    </div>
  );
}
