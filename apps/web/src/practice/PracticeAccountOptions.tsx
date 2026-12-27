import { PRACTICE_STEPS, practiceOutcome, readStartingCash, SIM_CASH, stepped, type PracticeStep, type PracticeTrading } from "@stockwatcher/app-state";
import type { IconName, PaperTrades } from "@stockwatcher/chart-core";
import { Icon } from "@stockwatcher/chart-web";
import { Button, cn, Dialog, DialogClose, DialogContent, DialogTitle, Input, ScrollArea, Stepper, Switch, Tip, ToggleGroup, ToggleGroupItem } from "@stockwatcher/chart-web/ui";
import { useCallback, useState, useSyncExternalStore, type ReactNode } from "react";
import type { PaperChannel } from "../feed/types.ts";
import { showToast } from "../lib/toastStore.ts";
import { getAppStore, useApp } from "../state/store.ts";
import { money } from "./money.ts";
import { saveFile, tradesCsv } from "./tradesCsv.ts";
import { practiceMoney } from "./usePracticeTrading.tsx";

const dollars = (v: number) => `$${v.toLocaleString("en-US")}`;

/**
 * The Trades panel's options (owner, 2026-12-27; mock-up https://claude.ai/artifact/5gABLymU7ab5gTepN7PSPK):
 * the practice account's size, what each new trade starts from, and the past trades' export and
 * reset. "As intuitive and easy to digest as possible": icons, values in their own boxes, and stop
 * and target drawn as the trade they shape, with almost no sentences. Every control saves at once
 * (synced `practiceTrading`, packages/app-state), except the account size, which starts the
 * account over and so has its own button.
 */
export function PracticeAccountOptions({ paper, past }: { paper: PaperChannel; past: PaperTrades | null }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Tip label="Trades options">
        <Button variant="ghost" size="icon" aria-label="Trades options" aria-haspopup="dialog" onClick={() => setOpen(true)} className="shrink-0 text-muted-foreground">
          <Icon name="settings" />
        </Button>
      </Tip>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[calc(100dvh-2rem)] max-w-md flex-col gap-0 overflow-hidden p-0">
          <div className="flex items-center gap-2 px-5 pt-4 pb-2 max-[380px]:px-3.5">
            <DialogTitle className="not-sr-only m-0 flex-1 text-base font-semibold">Trades options</DialogTitle>
            <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="text-muted-foreground" />}>
              <Icon name="clear" />
            </DialogClose>
          </div>
          <ScrollArea className="flex min-h-0 flex-1 flex-col" viewportClassName="flex flex-col gap-2.5 px-5 pb-5 max-[380px]:px-3.5">
            <Options paper={paper} past={past} onDone={() => setOpen(false)} />
          </ScrollArea>
        </DialogContent>
      </Dialog>
    </>
  );
}

function Options({ paper, past, onDone }: { paper: PaperChannel; past: PaperTrades | null; onDone: () => void }) {
  const t = useApp((s) => s.practiceTrading);
  const cash = useApp((s) => s.simulatorCash);
  const state = useSyncExternalStore(useCallback((cb: () => void) => paper.subscribe(cb), [paper]), () => paper.latest());
  const set = (change: Partial<PracticeTrading>) => getAppStore().getState().setPracticeTrading(change);
  const step = (key: PracticeStep, label: string, text: string) => (
    <Stepper label={label} value={text} first={t[key] <= PRACTICE_STEPS[key][0]} last={t[key] >= PRACTICE_STEPS[key].at(-1)!} onStep={(by) => set({ [key]: stepped(key, t[key], by) })} />
  );
  const outcome = practiceOutcome(t, practiceMoney(state, cash));
  return (
    <>
      <BuyingPower key={cash} paper={paper} onDone={onDone} />
      <Group>Each trade</Group>
      <Row icon="layers">
        <ToggleGroup aria-label="Trade size by" size="sm" spacing={0.5} variant="segmented" className="mr-auto bg-background p-0.5" value={[t.sizeBy]} onValueChange={(v) => v[0] && set({ sizeBy: v[0] as PracticeTrading["sizeBy"] })}>
          <ToggleGroupItem value="risk" className="h-8 px-2.5 text-[13px] pointer-coarse:h-10">
            Risk
          </ToggleGroupItem>
          <ToggleGroupItem value="shares" className="h-8 px-2.5 text-[13px] pointer-coarse:h-10">
            Shares
          </ToggleGroupItem>
        </ToggleGroup>
        {t.sizeBy === "risk" ? step("riskPct", "Risk per trade", `${t.riskPct}%`) : step("shares", "Shares per trade", t.shares.toLocaleString("en-US"))}
      </Row>
      {/* The trade itself: up to the target, down to the stop, with what each is worth. */}
      <div className="relative grid overflow-hidden rounded-xl">
        <Side name="Target" amount={outcome && t.targetPct > 0 ? money(outcome.gain) : null} className="bg-good-bg" tone="text-good">
          {step("targetPct", "Profit target", t.targetPct > 0 ? `+${t.targetPct}%` : "Off")}
        </Side>
        <Side name="Stop" amount={outcome && t.stopPct > 0 ? money(-outcome.loss) : null} className="bg-critical-bg" tone="text-critical">
          {step("stopPct", "Stop loss", t.stopPct > 0 ? `−${t.stopPct}%` : "Off")}
        </Side>
        <svg viewBox="0 0 44 136" preserveAspectRatio="none" aria-hidden className="pointer-events-none absolute inset-y-0 left-3 h-full w-11 fill-none stroke-[2.4] [stroke-linecap:round] [stroke-linejoin:round] max-[380px]:left-1.5 max-[380px]:w-9">
          <path vectorEffect="non-scaling-stroke" className={cn("stroke-good transition-opacity", t.targetPct === 0 && "opacity-25")} d="M8 68 18 53l6 8 12-34M27 31l9-4 2 11" />
          <path vectorEffect="non-scaling-stroke" className={cn("stroke-critical transition-opacity", t.stopPct === 0 && "opacity-25")} d="M8 68 18 83l6-8 12 34M27 105l9 4 2-11" />
          <circle cx="8" cy="68" r="4" className="fill-foreground stroke-none" />
        </svg>
      </div>
      <Group>Orders</Group>
      <Row icon="fee" label="Fee">
        {step("feeUsd", "Fee per trade", `$${t.feeUsd.toFixed(2)}`)}
      </Row>
      <Row icon="confirm" label="Confirm orders">
        <Switch aria-label="Confirm orders" checked={t.confirm} onCheckedChange={(confirm) => set({ confirm })} className="pointer-coarse:after:absolute pointer-coarse:after:-inset-3.5" />
      </Row>
      <PastTrades paper={paper} past={past} onDone={onDone} />
    </>
  );
}

const Group = ({ children }: { children: ReactNode }) => <h3 className="m-0 mt-2.5 text-xs font-medium text-text-faint">{children}</h3>;

function Row({ icon, label, children }: { icon: IconName; label?: string; children: ReactNode }) {
  return (
    <div className="flex min-h-11 items-center gap-3 max-[380px]:gap-2">
      <span aria-hidden className={cn("grid size-10 shrink-0 place-items-center rounded-xl bg-bg-raised text-foreground [&_svg]:size-5", !label && "max-[380px]:hidden")}>
        <Icon name={icon} />
      </span>
      {label && <span className="min-w-0 flex-1 text-sm font-medium">{label}</span>}
      {children}
    </div>
  );
}

function Side({ name, amount, tone, className, children }: { name: string; amount: string | null; tone: string; className: string; children: ReactNode }) {
  return (
    <div className={cn("flex min-h-17 items-center gap-2 py-2.5 pr-2.5 pl-16 max-[380px]:pr-1.5 max-[380px]:pl-12", className)}>
      <span className="flex min-w-0 flex-1 flex-col text-sm leading-tight font-medium">
        {name}
        {amount && <span className={cn("text-[13px] font-semibold tabular-nums", tone)}>{amount}</span>}
      </span>
      {children}
    </div>
  );
}

/** The practice account's size. Saving starts the account over with it; the past trades stay. */
function BuyingPower({ paper, onDone }: { paper: PaperChannel; onDone: () => void }) {
  const cash = useApp((s) => s.simulatorCash);
  const [text, setText] = useState(dollars(cash));
  const [touched, setTouched] = useState(false);
  const next = readStartingCash(text);
  const state = paper.latest();
  const now = state?.account.buyingPower ?? cash;
  const busy = !!state && (state.positions.some((p) => p.qty !== 0) || state.orders.some((o) => o.status === "open" || o.status === "pending" || o.status === "triggered"));
  // The same amount can be started over with too, once some of it is gone.
  const offer = next !== null && (next !== cash || (touched && now !== cash));
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (!offer) return;
        getAppStore().getState().setSimulatorCash(next);
        paper.send({ type: "paper.reset" });
        showToast(`Practice starts over with ${dollars(next)}.`);
        onDone();
      }}
    >
      <div className="flex min-h-12 items-center gap-3 max-[380px]:gap-2">
        <span aria-hidden className="grid size-10 shrink-0 place-items-center rounded-xl bg-bg-raised [&_svg]:size-5">
          <Icon name="wallet" />
        </span>
        <label htmlFor="practice-buying-power" className="min-w-0 flex-1 text-sm font-medium">
          Buying power
        </label>
        <Input
          id="practice-buying-power"
          inputMode="decimal"
          autoComplete="off"
          value={text}
          onFocus={() => setTouched(true)}
          onChange={(e) => setText(e.target.value)}
          aria-invalid={next === null}
          className="h-11 w-32 bg-background text-right text-xl font-semibold tabular-nums max-[380px]:w-28 pointer-coarse:text-xl"
        />
      </div>
      {next === null && (
        <p role="alert" className="m-0 text-right text-xs text-warning">
          {dollars(SIM_CASH.min)} to {dollars(SIM_CASH.max)}
        </p>
      )}
      {offer && (
        <Button type="submit" className="h-10 w-full animate-in duration-150 fade-in-0 slide-in-from-top-1 motion-reduce:animate-none pointer-coarse:h-11">
          Start over with {dollars(next)}
        </Button>
      )}
      {offer && busy && <p className="m-0 text-center text-xs text-text-faint">Drops your open trades</p>}
    </form>
  );
}

/** Export, and reset: today's trades or all of them, and the account with either. Asks once: trades cannot be brought back. */
function PastTrades({ paper, past, onDone }: { paper: PaperChannel; past: PaperTrades | null; onDone: () => void }) {
  const [asking, setAsking] = useState(false);
  const trades = past?.trades ?? [];
  const reset = (today: boolean) => {
    paper.send(today ? { type: "paper.trades.clear", today } : { type: "paper.trades.clear" });
    paper.send({ type: "paper.reset" });
    showToast(today ? "Today's trades deleted." : "All trades deleted.");
    onDone();
  };
  const button = "h-10 pointer-coarse:h-11";
  if (asking)
    return (
      <section aria-label="Reset" className="mt-2 flex animate-in flex-col gap-2 duration-150 fade-in-0 motion-reduce:animate-none">
        <h3 className="m-0 text-center text-sm font-medium">Delete which trades?</h3>
        <div className="grid grid-cols-3 gap-2">
          <Button variant="secondary" className={button} onClick={() => reset(true)}>
            Today
          </Button>
          <Button variant="secondary" className={cn(button, "text-critical")} onClick={() => reset(false)}>
            All
          </Button>
          <Button variant="secondary" className={button} onClick={() => setAsking(false)} autoFocus>
            Keep
          </Button>
        </div>
      </section>
    );
  return (
    <div className="mt-2 grid grid-cols-2 gap-2">
      <Button
        variant="secondary"
        className={button}
        disabled={trades.length === 0}
        onClick={() => {
          saveFile("practice-trades.csv", tradesCsv(trades));
          showToast("Trades exported.");
        }}
      >
        <Icon name="download" /> Export
      </Button>
      <Button variant="secondary" className={button} onClick={() => setAsking(true)}>
        <Icon name="undo" /> Reset
      </Button>
    </div>
  );
}
