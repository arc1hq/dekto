import { beforeAll, expect, test } from "vitest";
import { compile, createRealm } from "./realm.test-helper.js";
import type { ChildNode, ParentNode, RootNode } from "./shadow-tree.js";

// Siblings placed in the same commit share their host sibling (Dekto's reconciler patch,
// docs/decisions/RECONCILER-PATCH.md). Ported from upstream's
// ReactDOMConsecutivePlacement-test.js (react/react#38333) to Dekto's host config: each
// case checks where the sibling can be found, or not found, by the order and identity
// of the host instances in the shadow tree. Both reconciler builds run every case.

const SOURCE = `import React, {Activity, Fragment, Suspense, use} from 'react';
import Reconciler from 'react-reconciler';
import {ConcurrentRoot} from 'react-reconciler/constants.js';
import {createHostConfig} from './src/host-config.ts';
import {createEmitter} from './src/op-emitter.ts';
import {Text, View} from './src/index.ts';
const emitter = createEmitter(globalThis.__dekto, error => { throw error; }, () => false);
const reconciler = Reconciler(createHostConfig(emitter, {current: 0}));
const fail = error => { throw error; };
const h = React.createElement;
const portal = (children, container) => reconciler.createPortal(children, container, null);
const never = new Promise(() => {});
function Row({id}) { return h(Text, null, String(id)); }
function Nothing() { return null; }
function Deep({children}) { return h(Fragment, null, h(Nothing), h(Fragment, null, h(Nothing), children)); }
function Suspend() { return use(never); }
function PortalItem({id, portals}) {
  return id % 3 === 1 ? portal(h(Text, null, 'p' + id), portals) : h(Text, null, String(id));
}
// An item's kind depends only on its key, so a kept key keeps its fiber and its host
// nodes. Raw text needs a Text parent, so element items are spans.
function Item({id, portals}) {
  const span = label => h(Text, null, label + id);
  switch (id % 6) {
    case 0: return span('h');
    case 1: return 't' + id;
    case 2: return h(Fragment, null, span('a'), span('b'));
    case 3: return h(Nothing);
    case 4: return h(Fragment, null, h(Nothing), span('n'));
    default: return portal(span('p'), portals);
  }
}
globalThis.api = {
  root(id) {
    const container = {type: 'Root', id, first: null, last: null};
    const root = reconciler.createContainer(container, ConcurrentRoot, null, false, null, '', fail, fail, fail, null);
    return {container, render: element => reconciler.updateContainer(element, root, null, null)};
  },
  portal, h, Activity, Fragment, Suspense, Text, View, Row, Nothing, Deep, Suspend, PortalItem, Item,
};`;

type Element = unknown;

interface Api {
  root(id: number): { container: RootNode; render(element: Element): void };
  portal(children: Element, container: RootNode): Element;
  h(type: unknown, props?: object | null, ...children: unknown[]): Element;
  readonly Activity: unknown;
  readonly Fragment: unknown;
  readonly Suspense: unknown;
  readonly Text: unknown;
  readonly View: unknown;
  /** A Text holding `id`. */
  readonly Row: unknown;
  /** Renders null. */
  readonly Nothing: unknown;
  /** Its children behind two Fragments, each after a Nothing. */
  readonly Deep: unknown;
  /** Suspends forever. */
  readonly Suspend: unknown;
  /** A Text holding `id`, or for every third id a portal into `portals`. */
  readonly PortalItem: unknown;
  /** One of six kinds by `id`: span, raw text, two spans, nothing, nothing and span, portal. */
  readonly Item: unknown;
}

const bundles = new Map<string, string>();
beforeAll(async () => {
  bundles.set("development", await compile(SOURCE));
  bundles.set("production", await compile(SOURCE, { production: true }));
});

/** A realm with four window roots: 0 and 2 for trees, 1 and 3 for their portals. */
function session(mode: string) {
  const runtime = createRealm(bundles.get(mode) ?? "", { roots: [0, 1, 2, 3] });
  const api = runtime.globals.api as Api;
  const mount = (id: number) => {
    const { container, render } = api.root(id);
    return {
      container,
      render(element: Element) {
        render(element);
        runtime.drain();
      },
    };
  };
  /** Keyed Rows, one per id. */
  const rows = (ids: readonly (number | string)[]) =>
    ids.map((id) => api.h(api.Row, { key: id, id }));
  return { runtime, api, mount, rows };
}

function childrenOf(parent: ParentNode): ChildNode[] {
  const children: ChildNode[] = [];
  for (let child = parent.first; child !== null; child = child.next)
    children.push(child);
  return children;
}

function textOf(node: ChildNode): string {
  return node.type === "Raw"
    ? node.text
    : childrenOf(node).map(textOf).join("");
}

function texts(parent: ParentNode): string[] {
  return childrenOf(parent).map(textOf);
}

/** The only child of a root: the element a test renders around its rows. */
function only(container: RootNode): ParentNode {
  const [child, ...rest] = childrenOf(container);
  if (child === undefined || child.type === "Raw" || rest.length > 0)
    throw new Error("expected one element under the root");
  return child;
}

/** The nodes' types, texts and hidden flags, as native would be told to draw them. */
function shape(node: ChildNode): unknown {
  return node.type === "Raw"
    ? [node.text, node.hidden]
    : [node.type, node.hidden, ...childrenOf(node).map(shape)];
}

function range(start: number, end: number): number[] {
  return Array.from({ length: end - start }, (_, index) => start + index);
}

const strings = (values: readonly number[]) => values.map(String);

for (const mode of ["development", "production"]) {
  test(`${mode}: inserts a run of siblings into an empty parent`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const list = (ids: readonly number[]) => api.h(api.View, null, rows(ids));
    const { container, render } = mount(0);
    render(list([]));
    const parent = only(container);
    render(list(range(0, 50)));
    expect(only(container)).toBe(parent);
    expect(texts(parent)).toEqual(strings(range(0, 50)));
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: inserts a run of siblings between stable siblings`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const list = (ids: readonly number[]) =>
      api.h(
        api.View,
        null,
        api.h(api.Text, null, "head"),
        rows(ids),
        api.h(api.Text, null, "tail"),
      );
    const { container, render } = mount(0);
    render(list([0, 99]));
    const parent = only(container);
    const [head, first, last, tail] = childrenOf(parent);
    render(list(range(0, 100)));
    const after = childrenOf(parent);
    expect(texts(parent)).toEqual(["head", ...strings(range(0, 100)), "tail"]);
    expect(after[0]).toBe(head);
    expect(after[1]).toBe(first);
    expect(after[100]).toBe(last);
    expect(after[101]).toBe(tail);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: inserts a run of text and fragments`, () => {
    const { runtime, api, mount } = session(mode);
    // Raw text lives in a Text; its element children are spans.
    const app = (show: boolean) =>
      api.h(
        api.Text,
        null,
        api.h(api.Text, null, "a"),
        show ? ["x", "y", "z"] : null,
        show
          ? api.h(
              api.Fragment,
              null,
              api.h(api.Text, null, "1"),
              api.h(api.Text, null, "2"),
            )
          : null,
        show ? "w" : null,
        api.h(api.Text, null, "b"),
      );
    const { container, render } = mount(0);
    render(app(false));
    const text = only(container);
    const [a, b] = childrenOf(text);
    render(app(true));
    expect(texts(text)).toEqual(["a", "x", "y", "z", "1", "2", "w", "b"]);
    expect(text.first).toBe(a);
    expect(text.last).toBe(b);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: finds a host sibling after components that render nothing`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const app = (ids: readonly number[]) =>
      api.h(
        api.View,
        null,
        rows(ids),
        api.h(api.Nothing),
        api.h(api.Deep, null, api.h(api.Text, null, "tail")),
      );
    const { container, render } = mount(0);
    render(app([]));
    const parent = only(container);
    const tail = parent.first;
    render(app(range(0, 20)));
    expect(texts(parent)).toEqual([...strings(range(0, 20)), "tail"]);
    expect(parent.last).toBe(tail);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: inserts runs nested in a stable fragment between placed siblings`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const app = (show: boolean) => {
      const shown = (...ids: string[]) => rows(show ? ids : []);
      return api.h(
        api.View,
        null,
        api.h(api.Text, null, "head"),
        shown("p1", "p2"),
        api.h(api.Fragment, null, shown("q1", "q2", "q3")),
        shown("p3", "p4"),
        api.h(api.Text, null, "tail"),
      );
    };
    const { container, render } = mount(0);
    render(app(false));
    const parent = only(container);
    const [head, tail] = childrenOf(parent);
    render(app(true));
    expect(texts(parent)).toEqual([
      "head",
      ...["p1", "p2", "q1", "q2", "q3", "p3", "p4"],
      "tail",
    ]);
    expect(parent.first).toBe(head);
    expect(parent.last).toBe(tail);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: does not take a portal's children as the host sibling of a run`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const { container, render } = mount(0);
    const { container: portals } = api.root(1);
    const app = (ids: readonly number[]) =>
      api.h(
        api.View,
        null,
        rows(ids),
        api.portal(api.h(api.Text, null, "portal"), portals),
        api.h(api.Text, null, "tail"),
      );
    render(app([]));
    const parent = only(container);
    const tail = parent.first;
    render(app(range(0, 5)));
    expect(texts(parent)).toEqual([...strings(range(0, 5)), "tail"]);
    expect(parent.last).toBe(tail);
    expect(texts(portals)).toEqual(["portal"]);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: inserts a run that holds new portals`, () => {
    const { runtime, api, mount } = session(mode);
    const { container, render } = mount(0);
    const { container: portals } = api.root(1);
    const app = (ids: readonly number[]) =>
      api.h(
        api.View,
        null,
        ids.map((id) => api.h(api.PortalItem, { key: id, id, portals })),
        api.h(api.Text, null, "tail"),
      );
    render(app([]));
    const parent = only(container);
    const tail = parent.first;
    render(app(range(0, 9)));
    expect(texts(parent)).toEqual(["0", "2", "3", "5", "6", "8", "tail"]);
    expect(parent.last).toBe(tail);
    expect(texts(portals)).toEqual(["p1", "p4", "p7"]);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: inserts a run before the content of a hidden Activity`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const app = (ids: readonly number[]) =>
      api.h(
        api.View,
        null,
        rows(ids),
        api.h(
          api.Activity,
          { mode: "hidden" },
          api.h(api.Text, null, "hidden"),
        ),
        api.h(api.Text, null, "tail"),
      );
    const { container, render } = mount(0);
    render(app([]));
    const parent = only(container);
    const [hidden, tail] = childrenOf(parent);
    expect(hidden?.hidden).toBe(true);
    render(app(range(0, 10)));
    const after = childrenOf(parent);
    expect(texts(parent)).toEqual([...strings(range(0, 10)), "hidden", "tail"]);
    expect(after[10]).toBe(hidden);
    expect(parent.last).toBe(tail);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: inserts a run before a Suspense boundary showing its fallback`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const app = (ids: readonly number[]) =>
      api.h(
        api.View,
        null,
        rows(ids),
        api.h(
          api.Suspense,
          { fallback: api.h(api.Text, null, "fallback") },
          api.h(api.Suspend),
        ),
        api.h(api.Text, null, "tail"),
      );
    const { container, render } = mount(0);
    render(app([]));
    const parent = only(container);
    const [fallback, tail] = childrenOf(parent);
    expect(texts(parent)).toEqual(["fallback", "tail"]);
    render(app(range(0, 10)));
    const after = childrenOf(parent);
    expect(texts(parent)).toEqual([
      ...strings(range(0, 10)),
      "fallback",
      "tail",
    ]);
    expect(after[10]).toBe(fallback);
    expect(parent.last).toBe(tail);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: keeps node identity when keyed rows are reversed or moved`, () => {
    const { runtime, api, mount, rows } = session(mode);
    const list = (ids: readonly number[]) => api.h(api.View, null, rows(ids));
    const { container, render } = mount(0);
    const ids = range(0, 30);
    render(list(ids));
    const parent = only(container);
    const nodes = new Map(
      childrenOf(parent).map((node) => [textOf(node), node]),
    );

    const reversed = ids.slice().reverse();
    render(list(reversed));
    expect(texts(parent)).toEqual(strings(reversed));

    const movedToFront = [...range(20, 30), ...range(0, 20)];
    render(list(movedToFront));
    expect(texts(parent)).toEqual(strings(movedToFront));
    for (const node of childrenOf(parent))
      expect(node).toBe(nodes.get(textOf(node)));
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode}: matches a fresh render after random inserts, moves and deletes`, () => {
    let seed = 1;
    // Deterministic xorshift, as upstream's test, so a failure reproduces.
    const random = () => {
      seed ^= seed << 13;
      seed ^= seed >>> 17;
      seed ^= seed << 5;
      return (seed >>> 0) / 4294967296;
    };
    let nextId = 0;
    const nextGroups = (groups: readonly (readonly number[])[]) =>
      groups.map((ids) => {
        const next = ids.filter(() => random() > 0.2);
        for (let index = next.length - 1; index > 0; index--) {
          if (random() < 0.3) {
            const other = Math.floor(random() * (index + 1));
            const swapped = next[index] ?? 0;
            next[index] = next[other] ?? 0;
            next[other] = swapped;
          }
        }
        const insertAt = Math.floor(random() * (next.length + 1));
        const inserted = range(0, Math.floor(random() * 8)).map(() => nextId++);
        return [
          ...next.slice(0, insertAt),
          ...inserted,
          ...next.slice(insertAt),
        ];
      });

    for (let run = 0; run < 6; run++) {
      seed = run + 1;
      const { runtime, api, mount } = session(mode);
      const live = mount(0);
      const { container: portals } = api.root(1);
      const fresh = mount(2);
      const { container: freshPortals } = api.root(3);
      const app = (
        groups: readonly (readonly number[])[],
        portalRoot: RootNode,
      ) =>
        api.h(
          api.Text,
          null,
          api.h(api.Text, null, "head"),
          groups.map((ids, group) =>
            api.h(
              api.Fragment,
              { key: group },
              ids.map((id) =>
                api.h(api.Item, { key: id, id, portals: portalRoot }),
              ),
            ),
          ),
          api.h(api.Text, null, "tail"),
        );

      let groups: readonly (readonly number[])[] = [[], [], []];
      live.render(app(groups, portals));
      for (let step = 0; step < 12; step++) {
        const before = new Map(
          childrenOf(only(live.container)).map((node) => [textOf(node), node]),
        );
        groups = nextGroups(groups);
        live.render(app(groups, portals));
        fresh.render(app(groups, freshPortals));
        expect(childrenOf(live.container).map(shape)).toEqual(
          childrenOf(fresh.container).map(shape),
        );
        expect(texts(portals).sort()).toEqual(texts(freshPortals).sort());
        fresh.render(null);
        for (const node of childrenOf(only(live.container))) {
          const previous = before.get(textOf(node));
          if (previous !== undefined) expect(node).toBe(previous);
        }
      }
      live.render(null);
      expect(live.container.first).toBe(null);
      expect(portals.first).toBe(null);
      expect(runtime.errors).toEqual([]);
    }
  });
}
