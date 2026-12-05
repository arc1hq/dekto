import { expect, test } from "vitest";
import { boundarySource, reportedMessage } from "./app-source.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

// The v58 `toolbar` host prop through the real reconciler and op emitter: a View sends
// it in the wire shape (the per-variant create, patch and reset cases are in
// wire-prop-cases.test-helper.ts), and any other host type throws at render before
// anything reaches native. `toolbar.ts` declares the roles (toolbar.test.ts).
const source = `
import { Component, createElement as h, useState } from "react";
import { render } from "./src/index.ts";
${boundarySource("null")}
let set;
function App({ first }) {
  const [node, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(node.type, { toolbar: node.toolbar }));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

interface Api {
  mount(first: unknown): void;
  set(next: unknown): void;
}

test("a View sends its role in the wire shape and a priority change patches it", () => {
  const realm = createRealm(bundle);
  const api = realm.globals.api as Api;
  api.mount({ type: "View", toolbar: { item: { priority: "low" } } });
  realm.drain();
  // An equal role rebuilt each render, and `standard` against an omitted priority,
  // send nothing.
  api.set({ type: "View", toolbar: { item: { priority: "low" } } });
  realm.drain();
  api.set({ type: "View", toolbar: { item: {} } });
  realm.drain();
  api.set({ type: "View", toolbar: { item: { priority: "standard" } } });
  realm.drain();
  expect(realm.errors).toEqual([]);
  const ops = realm.batches.flatMap((batch) => batch.ops);
  expect(ops).toEqual([
    {
      op: "create",
      id: expect.any(Number),
      kind: { view: { toolbar: { item: { priority: "low" } } } },
    },
    expect.objectContaining({ op: "append" }),
    {
      op: "patch",
      id: expect.any(Number),
      props: { toolbar: { set: { item: {} } } },
    },
  ]);
});

test.each(["Text", "TextInput"])("%s cannot take part in a toolbar", (type) => {
  const realm = createRealm(bundle);
  const api = realm.globals.api as Api;
  api.mount({ type, toolbar: { space: {} } });
  realm.drain();
  expect(realm.errors.flat().map(reportedMessage)).toContain(
    `${type} cannot take part in a toolbar`,
  );
  expect(JSON.stringify(realm.batches)).not.toMatch(/toolbar/);
});
