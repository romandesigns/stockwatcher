// One spring for the whole phone app (owner, 2026-12-28): its numbers are written in chart-native's
// motion.ts and nowhere else, so two things that move never feel different.
import { expect, test } from "bun:test";
import { Glob } from "bun";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const roots = [join(import.meta.dir, ".."), join(import.meta.dir, "../../../../packages/chart-native/src")];
const files = roots.flatMap((r) => [...new Glob("**/*.{ts,tsx}").scanSync(r)].filter((f) => !f.includes(".test.") && !f.endsWith("motion.ts")).map((f) => [f, readFileSync(join(r, f), "utf8")] as const));

test("spring numbers live in one place", () => {
  expect(files.length).toBeGreaterThan(80);
  for (const [f, src] of files) {
    if (/\b(damping|stiffness)\s*:/.test(src)) throw new Error(`${f} writes its own spring numbers`);
    for (const m of src.matchAll(/withSpring\(([^)]*)\)/g)) expect([f, /uiSpring/.test(m[1]!)]).toEqual([f, true]);
  }
});

test("sheets rise on the spring, and stay up showing what they held until they have left", () => {
  const sheet = files.find(([f]) => f === "sheets.tsx")![1];
  expect(sheet).toContain("withSpring(1, uiSpringSheet)");
  expect(sheet).toContain("<Modal visible={shown} transparent animationType=\"none\"");
  expect(sheet).toContain("if (open) held.current = { title, badge, children, tall };");
});
