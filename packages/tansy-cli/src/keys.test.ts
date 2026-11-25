import { EventEmitter } from "node:events";
import { expect, test } from "vitest";
import { isInteractive, type KeyInput, listenForKeys } from "./keys.js";

/** An input stream that records what is done to it. */
class FakeInput extends EventEmitter implements KeyInput {
  readonly isTTY: boolean;
  readonly calls: string[] = [];

  constructor(isTTY: boolean) {
    super();
    this.isTTY = isTTY;
  }

  setRawMode(raw: boolean): void {
    this.calls.push(`raw ${raw}`);
  }

  setEncoding(encoding: "utf8"): void {
    this.calls.push(encoding);
  }

  pause(): void {
    this.calls.push("pause");
  }

  resume(): void {
    this.calls.push("resume");
  }
}

test("a terminal's keys arrive one by one until it is given back", () => {
  const input = new FakeInput(true);
  const keys: string[] = [];
  expect(isInteractive(input)).toBe(true);
  const stop = listenForKeys(input, (key) => keys.push(key));
  expect(input.calls).toEqual(["raw true", "utf8", "resume"]);
  input.emit("data", "r");
  input.emit("data", "q\u0003\u{1f33c}");
  expect(keys).toEqual(["r", "q", "\u0003", "\u{1f33c}"]);
  stop();
  expect(input.calls.slice(3)).toEqual(["raw false", "pause"]);
  input.emit("data", "r");
  expect(keys).toHaveLength(4);
});

test("input that is not a terminal is not touched", () => {
  const input = new FakeInput(false);
  expect(isInteractive(input)).toBe(false);
  listenForKeys(input, () => {
    throw new Error("no key can be pressed");
  })();
  expect(input.calls).toEqual([]);
  expect(input.listenerCount("data")).toBe(0);
});
