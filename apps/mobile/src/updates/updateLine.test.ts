import { expect, test } from "bun:test";
import { updateLine } from "./updateLine";

const quiet = { ready: false, busy: false, result: null, made: "Dec 28, 1:02 AM" } as const;

test("a version that is ready wins over everything, and a tap restarts into it", () => {
  expect(updateLine({ ...quiet, ready: true, busy: true, result: "failed" })).toEqual({ text: "New version ready", action: "restart" });
});

test("newest is said only after asking", () => {
  expect(updateLine(quiet)).toEqual({ text: "Version of Dec 28, 1:02 AM", action: "check" });
  expect(updateLine({ ...quiet, result: "newest" }).text).toBe("Version of Dec 28, 1:02 AM · newest");
  expect(updateLine({ ...quiet, made: null }).text).toBe("This version");
});

test("no second check while one runs; a failed one can be tried again", () => {
  expect(updateLine({ ...quiet, busy: true }).action).toBeNull();
  expect(updateLine({ ...quiet, result: "failed" }).action).toBe("check");
});
