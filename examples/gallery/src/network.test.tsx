import { expect, test } from "vitest";
import type { Kind } from "../../../packages/dekto/src/protocol.js";
import {
  compileGallery,
  createGalleryRealm,
  textInputNamed,
  typed,
} from "./gallery.test-helper.js";

const script = await compileGallery();

const TITLE = "44 · Network";
const IDLE = "Idle: nothing is fetched until you press Fetch.";

/** One call the card made to the stubbed `fetch`, settled by the test. */
interface Call {
  readonly url: string;
  readonly signal: AbortSignal | undefined;
  resolve(response: Response): void;
  reject(error: unknown): void;
}

/**
 * The production gallery with `fetch` stubbed: every call is recorded and stays
 * pending until the test settles it, and an abort of its signal rejects it with the
 * signal's reason, as the runner's fetch does. No call reaches a network.
 */
function realm() {
  const calls: Call[] = [];
  const fetch = (input: string | URL | Request, init?: RequestInit) =>
    new Promise<Response>((resolve, reject) => {
      const signal = init?.signal ?? undefined;
      signal?.addEventListener("abort", () => reject(signal.reason));
      calls.push({ url: String(input), signal, resolve, reject });
    });
  const realm = createGalleryRealm(script, {
    globals: { fetch, AbortController, TextDecoder },
  });
  return {
    realm,
    calls,
    /**
     * Lets settled promises run their callbacks, then commits what they rendered.
     * The stub's promises settle in Node's microtask queue, which one host turn
     * empties; the card's updates then run as the realm's tasks. A turn that commits
     * nothing ends it, and 10 turns that keep committing fail the test.
     */
    async settle() {
      for (let turn = 0; turn < 10; turn++) {
        const before = realm.batches.length;
        await new Promise<void>((resolve) => setImmediate(resolve));
        realm.drain();
        if (realm.batches.length === before) return;
      }
      throw new Error("The card kept committing");
    },
  };
}

type Runtime = ReturnType<typeof realm>;

/** The card's live nodes, after every batch so far: kind and current text by id. */
function card(runtime: Runtime) {
  const kinds = new Map<number, Kind>();
  const texts = new Map<number, string>();
  const parents = new Map<number, number>();
  const children = new Map<number, number[]>();
  for (const op of runtime.realm.batches.flatMap((batch) => batch.ops)) {
    if (op.op === "create") {
      kinds.set(op.id, op.kind);
      if (op.kind.raw !== undefined) texts.set(op.id, op.kind.raw);
    } else if (op.op === "text") texts.set(op.id, op.text);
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
  const title = [...texts].find(([, text]) => text === TITLE)?.[0];
  const root = parents.get(parents.get(title ?? -1) ?? -1);
  if (root === undefined) throw new Error(`Missing gallery card: ${TITLE}`);
  const order: number[] = [];
  // A labelled View is a button: its title is not one of the card's texts.
  const visit = (id: number) => {
    order.push(id);
    if (kinds.get(id)?.view?.accessibility?.label !== undefined) return;
    for (const child of children.get(id) ?? []) visit(child);
  };
  visit(root);
  return {
    /** The card's texts but its buttons' titles, top to bottom, its title first. */
    texts: order.flatMap((id) => texts.get(id) ?? []),
    /** The card's button labelled `label`, if one is mounted. */
    button(label: string): number | undefined {
      return order.find(
        (id) => kinds.get(id)?.view?.accessibility?.label === label,
      );
    },
  };
}

/** The card's texts below its title and caption. */
function shown(runtime: Runtime): string[] {
  return card(runtime).texts.slice(2);
}

function press(runtime: Runtime, label: string) {
  const node = card(runtime).button(label);
  if (node === undefined) throw new Error(`Missing ${label} button`);
  runtime.realm.event({ node, kind: "press", priority: "discrete" });
}

/** The latest call to the stub; throws when the card made none. */
function lastCall(runtime: Runtime): Call {
  const call = runtime.calls.at(-1);
  if (!call) throw new Error("The card made no fetch call");
  return call;
}

test("the Network card starts idle with the default URL and fetches nothing", () => {
  const runtime = realm();
  expect(shown(runtime)).toEqual([IDLE]);
  expect(card(runtime).button("Fetch")).toBeDefined();
  expect(card(runtime).button("Cancel")).toBeUndefined();
  expect(runtime.calls).toEqual([]);
  expect(runtime.realm.errors).toEqual([]);
});

test("pressing Fetch shows loading with a Cancel button, and a second press while loading sends nothing", async () => {
  const runtime = realm();
  press(runtime, "Fetch");
  expect(runtime.calls.map((call) => call.url)).toEqual([
    "https://example.com/",
  ]);
  expect(shown(runtime)).toEqual(["Loading https://example.com/"]);
  expect(card(runtime).button("Cancel")).toBeDefined();
  press(runtime, "Fetch");
  await runtime.settle();
  expect(runtime.calls).toHaveLength(1);
  expect(shown(runtime)).toEqual(["Loading https://example.com/"]);
  expect(runtime.realm.errors).toEqual([]);
});

test("a response shows its status, header and byte counts and the body's first 200 characters", async () => {
  const runtime = realm();
  const field = textInputNamed(runtime.realm.batches, "Fetch URL");
  runtime.realm.event(typed(field, "http://127.0.0.1:8080/page", 1));
  press(runtime, "Fetch");
  expect(lastCall(runtime).url).toBe("http://127.0.0.1:8080/page");
  // 250 characters, the 200th a two-byte "é": the preview cuts by characters.
  const body = `${"a".repeat(199)}é${"b".repeat(50)}`;
  lastCall(runtime).resolve(
    new Response(body, {
      status: 200,
      statusText: "OK",
      headers: { "content-type": "text/html", "x-one": "1", "x-two": "2" },
    }),
  );
  await runtime.settle();
  expect(shown(runtime)).toEqual([
    "200 OK · 3 headers · 251 bytes",
    `${"a".repeat(199)}é`,
  ]);
  expect(card(runtime).button("Cancel")).toBeUndefined();
  expect(runtime.realm.errors).toEqual([]);
});

test("a failed fetch shows the error's message and code", async () => {
  const runtime = realm();
  press(runtime, "Fetch");
  lastCall(runtime).reject(
    Object.assign(new TypeError("Network request failed: refused"), {
      code: "connect",
    }),
  );
  await runtime.settle();
  expect(shown(runtime)).toEqual([
    "Error: Network request failed: refused (code connect)",
  ]);
  expect(card(runtime).button("Cancel")).toBeUndefined();
  expect(runtime.realm.errors).toEqual([]);
});

test("Cancel aborts the pending fetch and the card says it was cancelled", async () => {
  const runtime = realm();
  press(runtime, "Fetch");
  const call = lastCall(runtime);
  expect(call.signal?.aborted).toBe(false);
  press(runtime, "Cancel");
  expect(call.signal?.aborted).toBe(true);
  await runtime.settle();
  expect(shown(runtime)).toEqual(["Cancelled: the request was aborted."]);
  expect(card(runtime).button("Cancel")).toBeUndefined();
  expect(runtime.realm.errors).toEqual([]);
});

test("a second Fetch after a result replaces it; an empty statusText and a missing code are left out or say none", async () => {
  const runtime = realm();
  press(runtime, "Fetch");
  // No reason phrase: the status stands alone.
  lastCall(runtime).resolve(new Response("first", { status: 404 }));
  await runtime.settle();
  expect(shown(runtime)).toEqual(["404 · 1 header · 5 bytes", "first"]);
  press(runtime, "Fetch");
  expect(runtime.calls).toHaveLength(2);
  expect(shown(runtime)).toEqual(["Loading https://example.com/"]);
  // A rejection with no code still shows its message.
  lastCall(runtime).reject(new TypeError("Invalid URL"));
  await runtime.settle();
  expect(shown(runtime)).toEqual(["Error: Invalid URL (code none)"]);
  expect(runtime.realm.errors).toEqual([]);
});
