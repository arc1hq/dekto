import { expect, test } from "vitest";
import {
  boundarySource,
  mountAndSetIn,
  reportedMessage,
} from "./app-source.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

// A refused style is the app's mistake, but neither React's stack nor its component stack
// says where in the app it is. A development build puts React's owner stack after the
// error's own: each place a refusal can be thrown from gets the app's component, once.
const source = `
import { Component, createElement as h, useState } from "react";
import { Picker, render, Text, View } from "./src/index.ts";
${boundarySource()}
let set;
function App({ first }) {
  const [width, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, null,
    // A component of Dekto's own normalizes this one while it renders.
    h(Picker, { itemStyle: { fontSize: width === "picker" ? "big" : 13 } }),
    h(View, { style: { width: width === "picker" ? 1 : width } })));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;

/** The stacks of the reported errors whose message names `value`. */
function stacks(bundle: string, value: string, ...steps: unknown[]): string[] {
  const [first, ...next] = steps;
  const realm = mountAndSetIn(createRealm(bundle), first, ...next);
  // The realm's errors are of its own Error, so they are found by their message.
  return realm.errors
    .flat()
    .filter((error) => reportedMessage(error).includes(value))
    .map((error) => String(Reflect.get(Object(error), "stack")));
}

const owners = (stack: string) => stack.match(/\n\s*at App \(/g)?.length ?? 0;

test.each([
  ["while a host element is made", "wide"],
  ["while one is updated", 10, "wide"],
  ["while a component of Dekto's renders", "picker"],
])("a style refused %s names the app's component once", async (_, ...steps) => {
  const bundle = await compile(source);
  const value = steps.at(-1) === "picker" ? "big" : "wide";
  const found = stacks(bundle, value, ...steps);
  expect(found.length).toBeGreaterThan(0);
  for (const stack of found) expect(owners(stack)).toBe(1);
});

test("a production build leaves the stack as the engine made it", async () => {
  const bundle = await compile(source, { production: true });
  const found = stacks(bundle, "wide", "wide");
  expect(found.length).toBeGreaterThan(0);
  for (const stack of found) expect(owners(stack)).toBe(0);
});
