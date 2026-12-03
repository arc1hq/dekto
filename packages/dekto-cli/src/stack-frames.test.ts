import { expect, test } from "vitest";
import { bundlePath, failures } from "./engine-stacks.test-helper.js";
import { parseFrame } from "./stack-frames.js";

const at = (line: number, column: number, file = bundlePath) => ({
  file,
  line,
  column,
});

test("every line the engine printed is a frame", () => {
  const lines = failures.flatMap((line) =>
    line.type === "exception" ? line.stack.split("\n") : [],
  );
  const frames = lines
    .filter((line) => line !== "")
    .map((line) => parseFrame(line, bundlePath));
  expect(frames.length).toBeGreaterThan(50);
  expect(frames).not.toContain(null);
  const files = new Set(frames.map((frame) => frame?.position?.file));
  expect(files).toEqual(
    new Set([bundlePath, "<input>", "eval_script", undefined]),
  );
  for (const frame of frames)
    expect(frame?.position === null).toBe(frame?.note === "native");
});

test.each([
  [`    at f (${bundlePath}:22:21)`, "f", at(22, 21), null],
  [`    at ${bundlePath}:22:21`, null, at(22, 21), null],
  [`    at <anonymous> (${bundlePath}:1:2)`, null, at(1, 2), null],
  // Names may hold what separates a name from a place.
  [`    at a (b:1:2) c (${bundlePath}:3:4)`, "a (b:1:2) c", at(3, 4), null],
  [
    `    at x (${bundlePath}:1:1) (${bundlePath}:3:4)`,
    `x (${bundlePath}:1:1)`,
    at(3, 4),
    null,
  ],
  ["    at odd (name) (native)", "odd (name)", null, "native"],
  ["    at get (missing)", "get", null, "missing"],
  ["    at View (<anonymous>)", "View", null, null],
  ["    at <eval> (<input>:1:45)", "<eval>", at(1, 45, "<input>"), null],
  ["    at <input>:1:5", null, at(1, 5, "<input>"), null],
  ["at f (/my app (1)/x.js:1:2)", "f", at(1, 2, "/my app (1)/x.js"), null],
  ["at f (/other/app.js:1:2)", "f", at(1, 2, "/other/app.js"), null],
])("%s", (line, name, position, note) => {
  expect(parseFrame(line, bundlePath)).toEqual({ name, position, note });
});

test.each([
  "",
  "Error: no",
  "    at",
  "    at noon",
  "    at noon (or later)",
  "    at the price of 10:30:45",
  "    at f (a.js:1)",
  "    at f (a.js:12345678901:1)",
  "look at f (a.js:1:2)",
])("%j is no frame", (line) => {
  expect(parseFrame(line, bundlePath)).toBeNull();
});

test("a long hostile line is parsed in linear time", () => {
  // Quadratic matching of these would take minutes.
  for (const part of [" (", ":1", "1", "at ", `(${bundlePath}:`])
    parseFrame(`    at ${part.repeat(1_000_000 / part.length)}x)`, bundlePath);
});
