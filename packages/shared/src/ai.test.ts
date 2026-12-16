import { expect, test } from "bun:test";
import { isAiPanelMessage } from "./ai.ts";
import { parseServerMessage } from "./protocol.ts";

// parseServerMessage drops every type missing from SERVER_TYPES before the WS
// client's dispatch sees it. ai.panel shipped without that entry (2026-12-16),
// so the panel sat on "Connecting…" on web and phone while the server was
// sending it: the channel tests passed because they fed frames to apply()
// directly, past the parser. This goes through the parser, as the socket does.
test("an ai.panel frame survives parseServerMessage", () => {
  for (const live of [true, false]) {
    const raw = JSON.stringify({ type: "ai.panel", v: 1, live, beta: true });
    const msg = parseServerMessage(raw);
    expect(msg?.type).toBe("ai.panel");
    expect(isAiPanelMessage(msg)).toBe(true);
  }
});
