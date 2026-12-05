import { build } from "esbuild";
import { opsOf } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type { Batch, Event, Op } from "../../../packages/dekto/src/protocol.js";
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
}

/**
 * Bundles `index.tsx` as an IIFE, production unless `development` is set, with the
 * host defines and plugins every app bundle gets. Throws "Missing gallery bundle"
 * when esbuild emits nothing.
 */
export async function compileGallery(
  options: GalleryBuildOptions = {},
): Promise<string> {
  const compiled = await build({
    entryPoints: [new URL("./index.tsx", import.meta.url).pathname],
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
