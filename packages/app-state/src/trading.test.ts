import { describe, expect, test } from "bun:test";
import { alpacaUnavailable, parseBrokerStatus, parseStartingCash, parseTradingAccount, readStartingCash } from "./trading.ts";

describe("trading account settings", () => {
  test("only an explicit alpaca_paper routes", () => {
    expect(parseTradingAccount({ live: "alpaca_paper" }).live).toBe("alpaca_paper");
    for (const v of [null, undefined, "alpaca_paper", { live: "alpaca" }, { live: "alpaca_live" }, {}]) expect(parseTradingAccount(v).live).toBe("simulator");
  });

  test("the simulator's account size: whole dollars within the server's bounds, else the default", () => {
    expect(parseStartingCash({ startingCash: 200 })).toBe(200);
    for (const v of [null, {}, { startingCash: "200" }, { startingCash: 10 }, { startingCash: 1e9 }]) expect(parseStartingCash(v)).toBe(100_000);
    expect(readStartingCash("$1,500")).toBe(1500);
    for (const t of ["", " ", "abc", "20", "-200"]) expect(readStartingCash(t)).toBeNull();
  });

  test("broker status parses and flags an unusable route", () => {
    const s = parseBrokerStatus({ alpacaPaper: { configured: false, state: "not_configured", message: "set keys" } });
    expect(s).toEqual({ configured: false, state: "not_configured", message: "set keys" });
    expect(alpacaUnavailable(s)).toBe(true);
    expect(alpacaUnavailable(parseBrokerStatus({ alpacaPaper: { configured: true, state: "live", message: "" } }))).toBe(false);
    expect(parseBrokerStatus(42).state).toBe("unknown");
  });
});
