import { expect, test } from "vitest";
import {
  cardBody,
  compileGallery,
  createGalleryRealm,
  galleryCard,
  pressCardButton,
  settleGallery,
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
    settle: () => settleGallery(realm),
  };
}

type Runtime = ReturnType<typeof realm>;

function card(runtime: Runtime) {
  return galleryCard(runtime.realm.batches, TITLE);
}

/** The card's texts below its title and caption. */
function shown(runtime: Runtime): string[] {
  return cardBody(runtime.realm.batches, TITLE);
}

function press(runtime: Runtime, label: string) {
  pressCardButton(runtime.realm, TITLE, label);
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
