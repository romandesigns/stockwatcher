import { describe, expect, test } from "bun:test";
import type { PaperState } from "@stockwatcher/chart-core";
import { Dialog } from "@stockwatcher/chart-web/ui";
import type { OpportunityAlert, SetupEvidence } from "@stockwatcher/shared";
import { renderToStaticMarkup } from "react-dom/server";
import { OpportunityCard } from "./OpportunityCard.tsx";

const alert: OpportunityAlert = { symbol: "ROCK", kind: "runners.burst", at: 1000, price: 4, spreadBp: 100 };
const losing: SetupEvidence = { verdict: "losing", trades: 451, days: 21, wins: 160, net_pct: -3.4, gross_pct: -1.1, low_pct: -4.4, high_pct: -2.3, no_quote: 0, no_entry: 0, forward_trades: 0, forward_days: 0, need_trades: 100, need_days: 20 };
const state = (over: Partial<PaperState> = {}) => ({ type: "paper.state", simulated: true, seq: 1, account: { startingCash: 200, cash: 200, realizedPnl: 0, buyingPower: 200 }, orders: [], positions: [], ...over }) as PaperState;

const render = (over: Partial<Parameters<typeof OpportunityCard>[0]> = {}, s: PaperState | null = state()) =>
  renderToStaticMarkup(
    <Dialog open>
      <OpportunityCard alert={alert} price={4} now={5000} evidence={losing} trading={{ state: s, onPlace: () => {} }} onDone={() => {}} {...over} />
    </Dialog>,
  );
const button = (html: string) => html.match(/<button(?:(?!<button).)*Place practice order/s)![0];

describe("the opportunity card", () => {
  test("the record leads, the plan is sized from the $200 account, and nothing says buy", () => {
    const html = render();
    expect(html).toContain("Buying burst alerts so far");
    expect(html).toContain("Loses money");
    expect(html).toContain("−3.4%");
    // $4 of risk ÷ ($0.20 stop + $0.04 spread) = 16 shares.
    expect(html).toContain(">16<");
    expect(html).toContain("$64.00");
    expect(html).toContain("Of $200");
    expect(html).toContain("$0.64");
    expect(html).not.toMatch(/buy now/i);
    // Practice money: a losing record is said, never a lock.
    expect(button(html)).not.toMatch(/disabled=""/);
  });
  test("what would make it another trade blocks the order and says why", () => {
    const blocked = (html: string, why: string) => {
      expect(html).toContain(why);
      expect(button(html)).toMatch(/disabled=""/);
    };
    blocked(render({ price: null }), "Waiting for a live price.");
    blocked(render({ alert: { ...alert, past: true }, price: null }), "From a finished day.");
    blocked(render({}, state({ positions: [{ symbol: "ROCK", qty: 5, avgPrice: 4, realizedPnl: 0 }] as PaperState["positions"] })), "You already hold ROCK.");
    blocked(render({ price: 300, alert: { ...alert, price: 300 } }), "Not even one share");
    blocked(render({}, null), "Trading is not connected here.");
  });
  test("no record is said as such, and a late alert carries its age", () => {
    expect(render({ evidence: "none" })).toContain("No record yet");
    expect(render({ now: 1000 + 14 * 60_000, price: 4.4 })).toContain("Fired 14 min ago, price +10.0% since");
  });
});
