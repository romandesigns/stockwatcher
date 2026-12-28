import { describe, expect, test } from "bun:test";
import { DEFAULT_PANEL_ORDER, swapPanels } from "@stockwatcher/shared";
import { renderToStaticMarkup } from "react-dom/server";
import { panelsSection } from "./panelsSection.tsx";

const none = { dashboard: [], practice: [] };
const html = (dashboard = DEFAULT_PANEL_ORDER, practice = DEFAULT_PANEL_ORDER) => renderToStaticMarkup(<>{panelsSection(none, () => {}, { dashboard, practice }, () => {}).render()}</>);

describe("Settings → Panels", () => {
  test("time & sales has a switch on Practice and none on the Dashboard", () => {
    expect(html()).toContain('aria-label="Time &amp; sales on Practice"');
    expect(html()).not.toContain('aria-label="Time &amp; sales on Dashboard"');
  });

  test("Reset layout shows only while a page's panels were moved, and only for that page", () => {
    expect(html()).not.toContain("Reset layout");
    const moved = swapPanels(DEFAULT_PANEL_ORDER, "signals", "hot");
    expect(html(DEFAULT_PANEL_ORDER, moved)).toContain('aria-label="Reset layout on Practice"');
    expect(html(DEFAULT_PANEL_ORDER, moved)).not.toContain('aria-label="Reset layout on Dashboard"');
    expect(html(moved)).toContain('aria-label="Reset layout on Dashboard"');
    expect(html(swapPanels(moved, "signals", "hot"))).not.toContain("Reset layout");
  });
});
