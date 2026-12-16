import { build } from "esbuild";
import { expect } from "vitest";
import {
  opsOf,
  textAfter,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type {
  Batch,
  ColorValue,
  Event,
  Kind,
  Op,
} from "../../../packages/dekto/src/protocol.js";
import {
  createRealm,
  type Realm,
  type RealmOptions,
} from "../../../packages/dekto/src/realm.test-helper.js";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";

/**
 * The gallery bundle (production unless a test asks for development) and the realm it
 * runs in, for the gallery's tests.
 * Dev-only: `index.tsx` never imports this file, so no app bundle reaches it.
 */

/** How the gallery bundle is built. */
export interface GalleryBuildOptions {
  /** Minifies, as `scripts/bundle.mjs` does for a shipped app. */
  readonly minify?: boolean;
  /**
   * Defines `NODE_ENV` as development instead of production, so React's development
   * warnings reach the realm's `warnings`.
   */
  readonly development?: boolean;
  /** Source to bundle in place of `index.tsx`, as if it were a file beside it. */
  readonly entry?: string;
}

/**
 * Bundles `index.tsx`, or `entry`, as an IIFE, production unless `development` is set, with the
 * host defines and plugins every app bundle gets. Throws "Missing gallery bundle"
 * when esbuild emits nothing.
 */
export async function compileGallery(
  options: GalleryBuildOptions = {},
): Promise<string> {
  const { entry } = options;
  const here = (path: string) => new URL(path, import.meta.url).pathname;
  const compiled = await build({
    ...(entry === undefined
      ? { entryPoints: [here("./index.tsx")] }
      : { stdin: { contents: entry, loader: "tsx", resolveDir: here(".") } }),
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    jsx: "automatic",
    ...(options.minify === undefined ? {} : { minify: options.minify }),
    define: hostDefines(!(options.development ?? false)),
    plugins: hostPlugins(),
  });
  const script = compiled.outputFiles[0]?.text ?? "";
  if (!script) throw new Error("Missing gallery bundle");
  return script;
}

/**
 * Runs the gallery `script` in a realm whose host serves the environment (host
 * interface 3) and whose queue has drained once after the bundle's top level, so the
 * mount batch is committed on return. Every other realm option is the caller's.
 */
export function createGalleryRealm(
  script: string,
  options: Omit<RealmOptions, "environmentService" | "settle"> = {},
): Realm {
  return createRealm(script, {
    ...options,
    environmentService: true,
    settle: true,
  });
}

/**
 * Ids in the subtree of the card titled `title` (its View holds the title Text) in
 * `batch`, so a test finds a card's nodes by its title, not by where the card sits
 * on the page. Throws "Missing gallery card" when no card has that title.
 */
export function cardSubtree(
  batch: Batch | undefined,
  title: string,
): Set<number> {
  const children = new Map<number, number[]>();
  const parents = new Map<number, number>();
  let titleId: number | undefined;
  for (const op of batch?.ops ?? []) {
    if (op.op === "append" || op.op === "insert") {
      const siblings = children.get(op.parent);
      if (siblings) siblings.push(op.child);
      else children.set(op.parent, [op.child]);
      parents.set(op.child, op.parent);
    } else if (op.op === "create" && titleId === undefined) {
      if (op.kind.raw === title) titleId = op.id;
    }
  }
  const card = parents.get(parents.get(titleId ?? -1) ?? -1);
  if (card === undefined) throw new Error(`Missing gallery card: ${title}`);
  const ids = new Set<number>();
  const pending = [card];
  for (let id = pending.pop(); id !== undefined; id = pending.pop()) {
    ids.add(id);
    for (const child of children.get(id) ?? []) pending.push(child);
  }
  return ids;
}

/**
 * The id of the first TextInput created in `batches` whose accessibility label is
 * `label`. Throws "Missing <label> field" when none was created.
 */
export function textInputNamed(
  batches: readonly Batch[],
  label: string,
): number {
  for (const batch of batches)
    for (const op of batch.ops)
      if (
        op.op === "create" &&
        op.kind.text_input?.accessibility?.label === label
      )
        return op.id;
  throw new Error(`Missing ${label} field`);
}

/**
 * The discrete change_text event the host sends when typing leaves `text` in input
 * `node` at `revision`, with the caret at its end and no composition.
 */
export function typed(node: number, text: string, revision: number): Event {
  return {
    node,
    kind: "change_text",
    priority: "discrete",
    text,
    revision,
    selection: { anchor: text.length, head: text.length },
    composing: null,
    sync: false,
  };
}

/**
 * The id of the first View `batch` creates whose accessibility label is `label`.
 * Throws "Missing gallery node: <label>" when it creates none.
 */
export function labelled(batch: Batch | undefined, label: string): number {
  const node = opsOf(batch, "create").find(
    (op) => op.kind.view?.accessibility?.label === label,
  );
  if (!node) throw new Error(`Missing gallery node: ${label}`);
  return node.id;
}

/** Every create op of `runtime`'s batches, in commit order. */
export function creates(runtime: {
  readonly batches: readonly Batch[];
}): Extract<Op, { op: "create" }>[] {
  return runtime.batches.flatMap((batch) =>
    batch.ops.filter(
      (op): op is Extract<Op, { op: "create" }> => op.op === "create",
    ),
  );
}

/** A gallery card's live content, read from every batch committed so far. */
export interface GalleryCard {
  /** The card's texts but its buttons' titles, top to bottom, its title first. */
  readonly texts: readonly string[];
  /** The card's button labelled `label`, if one is mounted. */
  button(label: string): number | undefined;
}

/**
 * The card titled `title` after every batch of `batches`: each node's kind and current
 * text by id, so texts reflect later `text` ops and removed nodes are gone. Throws
 * "Missing gallery card" when no card has that title.
 */
export function galleryCard(
  batches: readonly Batch[],
  title: string,
): GalleryCard {
  const kinds = new Map<number, Kind>();
  const texts = new Map<number, string>();
  const parents = new Map<number, number>();
  const children = new Map<number, number[]>();
  for (const op of batches.flatMap((batch) => batch.ops)) {
    if (op.op === "create") {
      kinds.set(op.id, op.kind);
      if (op.kind.raw !== undefined) texts.set(op.id, op.kind.raw);
    } else if (op.op === "text" || op.op === "append_text")
      texts.set(op.id, textAfter(op, texts.get(op.id)));
    else if (op.op === "append" || op.op === "insert") {
      parents.set(op.child, op.parent);
      const siblings = children.get(op.parent) ?? [];
      const before = op.op === "insert" ? siblings.indexOf(op.before) : -1;
      siblings.splice(before < 0 ? siblings.length : before, 0, op.child);
      children.set(op.parent, siblings);
    } else if (op.op === "remove") {
      parents.delete(op.child);
      const siblings = children.get(op.parent) ?? [];
      siblings.splice(siblings.indexOf(op.child), 1);
    }
  }
  const titleId = [...texts].find(([, text]) => text === title)?.[0];
  const root = parents.get(parents.get(titleId ?? -1) ?? -1);
  if (root === undefined) throw new Error(`Missing gallery card: ${title}`);
  const order: number[] = [];
  // A labelled View is a button: its title is not one of the card's texts.
  const visit = (id: number) => {
    order.push(id);
    if (kinds.get(id)?.view?.accessibility?.label !== undefined) return;
    for (const child of children.get(id) ?? []) visit(child);
  };
  visit(root);
  return {
    texts: order.flatMap((id) => texts.get(id) ?? []),
    button: (label) =>
      order.find((id) => kinds.get(id)?.view?.accessibility?.label === label),
  };
}

/** What a button says by its look in the key window, and whether Return presses it. */
interface ButtonLook {
  readonly face: ColorValue | undefined;
  readonly title: ColorValue | undefined;
  readonly isDefault: boolean;
}

/** Every button that `batch` creates, by accessibility label. */
export function buttonLooks(
  batch: Batch | undefined,
): Record<string, ButtonLook> {
  const created = opsOf(batch, "create");
  const appended = opsOf(batch, "append");
  return Object.fromEntries(
    created.flatMap(({ id, kind }) => {
      const { accessibility, style, default_action } = kind.view ?? {};
      const label = accessibility?.label;
      if (accessibility?.role !== "button" || label === undefined) return [];
      const child = appended.find(({ parent }) => parent === id)?.child;
      const title = created.find((op) => op.id === child)?.kind.text;
      return [
        [
          label,
          {
            face: style?.background,
            title: title?.style?.color,
            isDefault: default_action === true,
          },
        ],
      ];
    }),
  );
}

/** The `open_window` and `close_window` ops of `batches`, in commit order. */
export function windowOps(...batches: (Batch | undefined)[]): Op[] {
  return batches.flatMap((batch) =>
    (batch?.ops ?? []).filter(
      (op) => op.op === "open_window" || op.op === "close_window",
    ),
  );
}

/** Asserts that `realm` told the developer of no error and handed native nothing caught. */
export function expectQuiet(realm: Pick<Realm, "errors" | "caught">): void {
  expect(realm.errors).toEqual([]);
  expect(realm.caught).toEqual([]);
}

/** The texts of the card titled `title` below its title and its one caption. */
export function cardBody(batches: readonly Batch[], title: string): string[] {
  return galleryCard(batches, title).texts.slice(2);
}

/**
 * Presses the button labelled `label` in the card titled `title`. Throws "Missing
 * <label> button" when the card has none mounted.
 */
export function pressCardButton(realm: Realm, title: string, label: string) {
  const node = galleryCard(realm.batches, title).button(label);
  if (node === undefined) throw new Error(`Missing ${label} button`);
  realm.event({ node, kind: "press", priority: "discrete" });
}

/**
 * Lets settled host promises run their callbacks, then commits what they rendered.
 * A host stub's promises settle in Node's microtask queue, which one host turn empties;
 * the card's updates then run as the realm's tasks. A turn that commits nothing ends it,
 * and 10 turns that keep committing throw "The card kept committing".
 */
export async function settleGallery(realm: Realm): Promise<void> {
  for (let turn = 0; turn < 10; turn++) {
    const before = realm.batches.length;
    await new Promise<void>((resolve) => setImmediate(resolve));
    realm.drain();
    if (realm.batches.length === before) return;
  }
  throw new Error("The card kept committing");
}
