import { expect, test } from "vitest";
import { compile, createRealm } from "./realm.test-helper.js";

// A control whose children are its label takes plain text, as `<Switch>Lamp</Switch>` and
// `<Checkbox>Lamp {count}</Checkbox>`: every string and number goes into one Text. The tree
// native gets is the one an app's own `<Text>` child gives, so the label's ink in Light, Dark
// and disabled, its place beside the face and the name native gives an unlabelled control
// are all that Text's. Any other mix of children stays as it is.
const source = `import React from 'react';
import {createRoot, Checkbox, DisclosureGroup, Switch, Text} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
const controls = {
  checkbox: (props, children) => h(Checkbox, {value: true, ...props}, ...children),
  switch: (props, children) => h(Switch, {value: false, ...props}, ...children),
  disclosure: (props, children) => h(DisclosureGroup, {...props, title: children.length === 1 ? children[0] : children}),
};
globalThis.api = {
  // The children as given, or wrapped in one Text as an app would.
  render(kind, props, children, wrapped) {
    root.render(controls[kind](props, wrapped ? [h(Text, null, ...children)] : children));
  },
  // Children of a Text and of a string.
  mixed(kind) { root.render(controls[kind]({}, [h(Text, null, 'Lamp'), ' on'])) },
};`;
const script = await compile(source);

type Kind = "checkbox" | "switch" | "disclosure";
type Child = string | number | boolean | null;

/** The batches of `steps`, each a render of `kind`, as given or wrapped in one Text. */
function batches(
  kind: Kind,
  steps: { props?: Record<string, unknown>; children: Child[] }[],
  wrapped: boolean,
) {
  const realm = createRealm(script, { caught: "errors" });
  const api = realm.globals.api as {
    render(
      kind: Kind,
      props: Record<string, unknown>,
      children: Child[],
      wrapped: boolean,
    ): void;
  };
  for (const { props = {}, children } of steps) {
    api.render(kind, props, children, wrapped);
    realm.drain();
  }
  return { batches: realm.batches, errors: realm.errors };
}

/** Expects `steps` given plainly to send what the same text in one Text sends. */
function sameAsText(
  kind: Kind,
  steps: { props?: Record<string, unknown>; children: Child[] }[],
) {
  const plain = batches(kind, steps, false);
  expect(plain.errors).toEqual([]);
  const text = batches(kind, steps, true);
  expect(text.errors).toEqual([]);
  expect(plain.batches).toEqual(text.batches);
  expect(plain.batches).toHaveLength(steps.length);
}

test("a Checkbox and a Switch take a string as their label, enabled and disabled", () => {
  for (const kind of ["checkbox", "switch"] as const)
    sameAsText(kind, [
      { children: ["Lamp"] },
      { props: { disabled: true }, children: ["Lamp"] },
      { props: { accessibilityLabel: "Desk lamp" }, children: ["Lamp"] },
    ]);
});

test("strings and numbers, with holes React skips, make one label that updates in place", () => {
  for (const kind of ["checkbox", "switch"] as const)
    sameAsText(kind, [
      { children: ["Lamp ", 3] },
      { children: ["Lamp ", 4] },
      { children: ["Lamp ", 4, false, null, " on"] },
      { children: [0] },
    ]);
});

test("a DisclosureGroup title may be a number or strings and numbers", () => {
  sameAsText("disclosure", [
    { children: [12] },
    { children: ["Files (", 12, ")"] },
    { children: ["Files (", 13, ")"] },
  ]);
});

test("a label of a Text and a string is left as it is, and native refuses its raw text", () => {
  for (const kind of ["checkbox", "switch", "disclosure"] as const) {
    const realm = createRealm(script, { caught: "errors" });
    (realm.globals.api as { mixed(kind: Kind): void }).mixed(kind);
    realm.drain();
    expect(String(realm.errors.flat())).toMatch(
      /cannot contain raw text; wrap strings and numbers in Text/,
    );
  }
});
