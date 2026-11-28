import { describe, expect, test } from "bun:test";
import { parseRunnersNotice } from "./runnersNotify.ts";
import { spikeWarningView } from "./spikeWarning.ts";

describe("spiking warning", () => {
  test("only an explicit true shows it, in the server's words", () => {
    // The same sentence as crates/server/src/alerts/spike.rs `LABEL` (the notice body's last line).
    expect(spikeWarningView(true)?.label).toBe("Spiking: likely near the top, wait for a pullback");
    expect(spikeWarningView(true)?.short).toBe("Spiking");
    expect(spikeWarningView(true)?.aria).toContain("near the top of a spike");
    // A warning, never a hold (owner, 2026-11-28): nothing may say it was kept from the phone.
    expect(spikeWarningView(true)?.aria).not.toContain("phone");
    for (const v of [false, null, undefined, "true", 1]) expect(spikeWarningView(v)).toBeNull();
  });

  test("runners.notice carries spike only when true", () => {
    const frame = { type: "runners.notice", id: "runners-breakout-POM-1-1", alertId: "POM-1", symbol: "POM", kind: "runners.breakout", title: "t", body: "b", at: 1 };
    expect(parseRunnersNotice({ ...frame, spike: true })!.spike).toBe(true);
    expect(parseRunnersNotice({ ...frame, spike: null })!.spike).toBeUndefined();
    expect(parseRunnersNotice(frame)!.spike).toBeUndefined();
  });
});
