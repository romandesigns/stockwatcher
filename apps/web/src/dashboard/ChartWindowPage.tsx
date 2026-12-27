import { useCallback, useEffect, useRef, useState } from "react";
import { AlertForm } from "../alerts/AlertForm.tsx";
import { ConnectionGate, type Connection } from "../ConnectionGate.tsx";
import { DEFAULT_SYMBOL, followServer } from "../feed/source.ts";
import { useCandidates } from "../feed/useCandidates.ts";
import { usePaperTrading } from "../feed/usePaperTrading.ts";
import { usePracticeTrading } from "../practice/usePracticeTrading.tsx";
import { Toaster } from "../lib/toast.tsx";
import { AppSettingsDialog } from "../nav/settings.tsx";
import { TickerSearch } from "../search/TickerSearch.tsx";
import { getAppStore, useApp } from "../state/store.ts";
import { useAppliedTheme } from "../theme/useAppliedTheme.ts";
import { ChartCell, type CellLook } from "./ChartCell.tsx";
import { browserChannel, type WindowChannel } from "./chartWindows.ts";
import type { PopoutTarget } from "./chartWindowOpen.ts";
import { usePanel } from "./usePanel.ts";

/** The practice page marks its last bar the same way (App.tsx `look`). */
const PRACTICE_LOOK: CellLook = { formingLabel: "Forming" };

/**
 * A dashboard (or practice page) chart in its own window (owner, 2026-12-21: "detachable so I drag them into a
 * separate monitor"). main.tsx renders this instead of the app when the page was opened as one
 * (`?popout=chart…`, or the desktop shell's injected values). The whole window is the one chart,
 * at any size: the same ChartCell as on the dashboard, on the same slot of the synced panel, so a
 * ticker, a timeframe, indicators, drawings and alerts changed here are the dashboard's own, and
 * its own socket brings the live data. The header's arrow (or closing the window) sends it back.
 */
export function ChartWindowPage({ target }: { target: PopoutTarget }) {
  useAppliedTheme();
  return (
    <div className="flex h-dvh min-h-0 flex-col bg-background p-1.5 text-foreground">
      <ConnectionGate source={target.kind === "practice" ? "replay" : "live"} notify={false}>
        {(c) => <ChartWindow target={target} {...c} />}
      </ConnectionGate>
      <AppSettingsDialog />
      <AlertForm />
      <Toaster />
    </div>
  );
}

function ChartWindow({ target, choice, feed }: { target: PopoutTarget } & Connection) {
  const [app] = useState(() => getAppStore().getState());
  const { panel, actions } = usePanel(target.kind);
  const slot = panel.slots[target.slot]!;
  // The slot's ticker (the dashboard pinned it on the way out); the URL's until the synced value arrives.
  const symbol = slot.symbol ?? target.symbol ?? DEFAULT_SYMBOL;
  const [clockDay, setClockDay] = useState<string | null>(null);
  const onDay = useCallback((day: string | null) => {
    if (day) setClockDay(day);
  }, []);
  const candidates = useCandidates(choice, clockDay, feed.symbols);
  const current = followServer(choice, candidates.server);
  const { trading, confirm: confirmOrder } = usePracticeTrading(usePaperTrading(feed), target.kind === "practice");
  const searchOpen = useApp((s) => s.searchOpen);
  const recents = useApp((s) => s.searchRecents);

  useEffect(() => {
    document.title = `${symbol} · chart ${target.slot + 1} · stockwatcher`;
  }, [symbol, target.slot]);

  // What the window shows now, for its goodbye.
  const view = useRef({ symbol, timeframe: slot.timeframe as string });
  useEffect(() => {
    view.current = { symbol, timeframe: slot.timeframe };
  }, [symbol, slot.timeframe]);
  const channel = useRef<WindowChannel | null>(null);
  const said = useRef(false);
  const goodbye = useCallback(() => {
    if (said.current) return;
    said.current = true;
    channel.current?.post({ t: "bye", kind: target.kind, slot: target.slot, ...view.current });
  }, [target]);
  useEffect(() => {
    const ch = browserChannel();
    channel.current = ch;
    if (!ch) return;
    // Opened (or reloaded): claim the slot. Then answer every ping until the dashboard says close.
    ch.post({ t: "here", kind: target.kind, slot: target.slot, fresh: true });
    const off = ch.listen((m) => {
      if (m.kind !== target.kind || said.current) return;
      if (m.t === "ping") ch.post({ t: "here", kind: target.kind, slot: target.slot });
      if (m.t === "close" && m.slot === target.slot) {
        said.current = true; // brought back: the dashboard already has the chart
        window.close();
      }
    });
    const onHide = () => goodbye();
    window.addEventListener("pagehide", onHide);
    return () => {
      off();
      window.removeEventListener("pagehide", onHide);
      channel.current = null;
    };
  }, [target, goodbye]);

  const returnHome = useCallback(() => {
    goodbye();
    window.close();
  }, [goodbye]);

  // A ticker picked here loads into this chart; every chart while the panel is linked (the paperclip), as on the dashboard.
  const pick = useCallback((s: string) => (panel.linked ? actions.loadIntoSelected(s) : actions.setSymbol(target.slot, s)), [actions, panel.linked, target.slot]);
  // Ticker quick-open, as on the dashboard (Ctrl+P / ⌘P).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (e.key === "p" || e.key === "P")) {
        e.preventDefault();
        app.setSearchOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [app]);
  const noop = useCallback(() => undefined, []);
  const openSearch = useCallback(() => app.setSearchOpen(true), [app]);

  return (
    <>
      <ChartCell
        kind={target.kind}
        index={target.slot}
        slot={slot}
        symbol={symbol}
        feed={feed}
        trading={trading}
        selected
        showSelection={false}
        multi={false}
        fixture={current.fixtureData}
        look={target.kind === "practice" ? PRACTICE_LOOK : undefined}
        onSelect={noop}
        onFocusSelect={noop}
        onPickTicker={openSearch}
        onDay={onDay}
        windowControl={{ mode: "in", onReturn: returnHome }}
      />
      <TickerSearch open={searchOpen} onOpenChange={app.setSearchOpen} symbols={candidates.symbols} search={feed.quoteSearch} mock={current.fixtureData} current={symbol} recents={recents} onSelect={pick} />
      {confirmOrder}
    </>
  );
}
