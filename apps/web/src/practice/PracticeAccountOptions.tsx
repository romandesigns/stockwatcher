import { readStartingCash, SIM_CASH } from "@stockwatcher/app-state";
import { Icon } from "@stockwatcher/chart-web";
import { Button, Dialog, DialogClose, DialogContent, DialogTitle, Tip } from "@stockwatcher/chart-web/ui";
import { formatSize, type PaperTrades } from "@stockwatcher/chart-core";
import { useCallback, useState, useSyncExternalStore } from "react";
import type { PaperChannel } from "../feed/types.ts";
import { showToast } from "../lib/toastStore.ts";
import { Amount } from "../nav/TradingAccountPanel.tsx";
import { getAppStore, useApp } from "../state/store.ts";
import { money } from "./money.ts";

const dollars = (v: number) => v.toLocaleString("en-US", { style: "currency", currency: "USD" });

/**
 * The Trades panel's options (owner, 2026-12-27: an icon on the panel that opens a dialog "in
 * which I can add or modify the buying power for trade practicing"). It is the simulator's account
 * size (synced `simulatorAccount`, also in Settings → Trading), but here saving takes effect at
 * once: the server leaves an account with trades in it alone until its next reset, so this resets
 * the practice one. The two messages may arrive in either order; a fresh account takes a new size.
 * The past trades are the server's own list and stay, until "Reset everything" empties that too.
 */
export function PracticeAccountOptions({ paper, past }: { paper: PaperChannel; past: PaperTrades["totals"] | null }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Tip label="Trades options">
        <Button variant="ghost" size="icon" aria-label="Trades options" aria-haspopup="dialog" onClick={() => setOpen(true)} className="shrink-0 text-muted-foreground">
          <Icon name="settings" />
        </Button>
      </Tip>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-w-sm gap-4 p-4">
          <div className="flex items-center gap-2">
            <DialogTitle className="not-sr-only m-0 flex-1 text-base font-semibold">Trades options</DialogTitle>
            <DialogClose render={<Button variant="ghost" size="icon" aria-label="Close" className="text-muted-foreground" />}>
              <Icon name="clear" />
            </DialogClose>
          </div>
          <BuyingPower paper={paper} onDone={() => setOpen(false)} />
          <ResetAll paper={paper} past={past} onDone={() => setOpen(false)} />
        </DialogContent>
      </Dialog>
    </>
  );
}

function BuyingPower({ paper, onDone }: { paper: PaperChannel; onDone: () => void }) {
  const cash = useApp((s) => s.simulatorCash);
  const state = useSyncExternalStore(useCallback((cb: () => void) => paper.subscribe(cb), [paper]), () => paper.latest());
  const now = state?.account.buyingPower ?? cash;
  const busy = !!state && (state.positions.some((p) => p.qty !== 0) || state.orders.some((o) => o.status === "open" || o.status === "pending" || o.status === "triggered"));
  return (
    <div className="-mx-3">
      <Amount
        key={cash}
        id="practice-buying-power"
        label="Buying power"
        before="$"
        value={cash}
        read={readStartingCash}
        again={now !== cash}
        onSave={(v) => {
          getAppStore().getState().setSimulatorCash(v);
          paper.send({ type: "paper.reset" });
          showToast(`Practice starts over with ${dollars(v)}.`);
          onDone();
        }}
        note={`You have ${dollars(now)} left. Saving starts over with this amount${busy ? " and drops your open positions and orders" : ""}. Your past trades stay.`}
        wrong={`Enter $${SIM_CASH.min} to $${SIM_CASH.max.toLocaleString("en-US")}.`}
      />
    </div>
  );
}

/** Past trades, their total and today's result, all back to nothing (owner, 2026-12-27). Asks once: the trades cannot be brought back. */
function ResetAll({ paper, past, onDone }: { paper: PaperChannel; past: PaperTrades["totals"] | null; onDone: () => void }) {
  const [asking, setAsking] = useState(false);
  const count = past?.trades ?? 0;
  const trades = `${formatSize(count)} past trade${count === 1 ? "" : "s"}`;
  return (
    <section aria-label="Results" className="flex flex-col gap-1.5">
      <h3 className="m-0 text-sm font-medium">Results</h3>
      <p className="m-0 text-xs text-text-faint" aria-live="polite">
        {asking ? `Delete ${count > 0 ? `${count > 1 ? "all " : ""}${trades}, the total` : "the total"} and today's result? This can't be undone.` : `${trades}, ${money(past?.result ?? 0)} in total.`}
      </p>
      <div className="flex gap-2 pt-1">
        {asking ? (
          <>
            <Button
              variant="secondary"
              size="sm"
              className="text-critical pointer-coarse:h-11"
              onClick={() => {
                paper.send({ type: "paper.trades.clear" });
                paper.send({ type: "paper.reset" });
                showToast("Practice results reset.");
                onDone();
              }}
            >
              Delete and reset
            </Button>
            <Button variant="ghost" size="sm" className="pointer-coarse:h-11" onClick={() => setAsking(false)}>
              Keep
            </Button>
          </>
        ) : (
          <Button variant="secondary" size="sm" className="pointer-coarse:h-11" onClick={() => setAsking(true)}>
            Reset everything
          </Button>
        )}
      </div>
    </section>
  );
}
