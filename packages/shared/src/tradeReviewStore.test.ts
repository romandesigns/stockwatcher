import { describe, expect, test } from "bun:test";
import type { ReviewAcct, TradeNotes, TradeReviewApi, TradeReviewView } from "./tradeReview.ts";
import { createTradeReviewStore } from "./tradeReviewStore.ts";

const EMPTY: TradeNotes = { checks: {}, habits: [], done: false };
function rig() {
  const saved = new Map<string, TradeNotes>();
  const log: string[] = [];
  const r = { rev: 1, down: false, gate: null as Promise<void> | null };
  const view = (acct: ReviewAcct) =>
    ({ rev: r.rev, acct, trades: ["a", "b"].map((id) => ({ id, review: saved.get(`${acct}:${id}`) ?? EMPTY })), rules: [], groups: [], open: [], orphans: 0, todo: 2, stats: {}, enough: 20 }) as unknown as TradeReviewView;
  const write = async (what: string) => {
    await r.gate;
    if (r.down) throw new Error("The server can't be reached.");
    log.push(what);
    r.rev++;
  };
  const api: TradeReviewApi = {
    async view(acct) {
      log.push(`view ${acct}`);
      const v = view(acct);
      if (acct === "real") await Bun.sleep(5);
      return v;
    },
    async review(acct, id, review) {
      await write(`review ${acct} ${id} ${review.setup ?? "-"} ${review.lesson ?? "-"}`);
      saved.set(`${acct}:${id}`, review);
    },
    importReport: async (_t, save) => (save && (await write("import")), { kind: "Robinhood", undo: 9 }) as never,
    undo: (t) => write(`undo ${t}`),
    addRule: (t) => write(`rule ${t}`),
    setRule: (id, on) => write(`rule ${id} ${on}`),
  };
  return { ...r, r, api, log, s: createTradeReviewStore(api) };
}
const notes = (s: ReturnType<typeof createTradeReviewStore>, id: string) => s.get().view!.trades.find((t) => t.id === id)!.review;

describe("an open trade review", () => {
  test("edits show at once, go one by one, and the last of quick ones wins", async () => {
    const { s, r, log } = rig();
    await s.load();
    let go = () => {};
    r.gate = new Promise((done) => (go = done));
    s.review("a", { setup: "Pullback" });
    s.review("a", { lesson: "Wait" });
    s.review("b", { setup: "Breakout" });
    expect(notes(s, "a")).toEqual({ ...EMPTY, setup: "Pullback", lesson: "Wait" });
    go();
    await Bun.sleep(30);
    expect(log.filter((l) => l.startsWith("review")).at(-1)).toBe("review real b Breakout -");
    expect(log).toContain("review real a Pullback Wait");
    expect(notes(s, "a").lesson).toBe("Wait");
    expect(s.get().view!.rev).toBe(r.rev);
  });

  test("a failed save keeps the words on screen, across an account switch, until a retry lands", async () => {
    const { s, r, log } = rig();
    await s.load();
    r.down = true;
    s.review("a", { lesson: "Mine" });
    await Bun.sleep(5);
    expect(s.get().unsaved).toBe("The server can't be reached.");
    s.setAcct("practice");
    await Bun.sleep(10);
    expect(notes(s, "a").lesson).toBeUndefined();
    s.setAcct("real");
    await Bun.sleep(10);
    expect(notes(s, "a").lesson).toBe("Mine");
    r.down = false;
    s.retry();
    await Bun.sleep(15);
    expect([s.get().unsaved, log.filter((l) => l.startsWith("review")).length]).toEqual([null, 1]);
  });

  test("a slow answer for the account just left is dropped", async () => {
    const { s } = rig();
    void s.load();
    s.setAcct("practice");
    await Bun.sleep(15);
    expect(s.get().view!.acct).toBe("practice");
  });

  test("another device's change reloads; this view's own version does not", async () => {
    const { s, r, log } = rig();
    await s.load();
    s.sawRev(1);
    expect(log.length).toBe(1);
    r.rev = 2;
    s.sawRev(2);
    await Bun.sleep(10);
    expect([log.length, s.get().view!.rev]).toEqual([2, 2]);
  });

  test("adding a report shows the real account; rules report whether they were kept", async () => {
    const { s, r } = rig();
    s.setAcct("practice");
    await Bun.sleep(1);
    expect((await s.add("x")).undo).toBe(9);
    expect([s.get().acct, s.get().view!.acct]).toEqual(["real", "real"]);
    expect(await s.addRule("Wait")).toBe(true);
    r.down = true;
    expect(await s.setRule("c1", false)).toBe(false);
    expect(s.get().unsaved).not.toBeNull();
  });
});
