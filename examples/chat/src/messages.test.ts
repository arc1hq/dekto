import { afterEach, expect, test, vi } from "vitest";
import { type ReplyRequest, readReply } from "./messages.js";

afterEach(() => vi.unstubAllGlobals());

const REQUEST: ReplyRequest = {
  address: "http://127.0.0.1:4117",
  model: "claude-opus-5-5",
  apiKey: "",
  turns: [{ role: "user", content: "Hello" }],
  signal: new AbortController().signal,
};

/** Reads a reply whose server answers with `response`; gives its pieces and its end. */
async function read(response: Response, change: Partial<ReplyRequest> = {}) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () => response);
  vi.stubGlobal("fetch", fetch);
  const pieces: string[] = [];
  const end = await readReply({ ...REQUEST, ...change }, (text) =>
    pieces.push(text),
  ).catch((error: unknown) => error);
  const [url, init] = fetch.mock.calls[0] ?? [];
  return { pieces, end, url: String(url), init };
}

const stream = (...events: readonly { readonly type: string }[]) =>
  new Response(
    events
      .map(
        (event) => `event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`,
      )
      .join(""),
  );
const delta = (type: string, fields: object) => ({
  type: "content_block_delta",
  index: 0,
  delta: { type, ...fields },
});
const text = (piece: string) => delta("text_delta", { text: piece });
const ended = (stop_reason: string) => ({
  type: "message_delta",
  delta: { stop_reason },
});
const STOP = { type: "message_stop" };

test("the request is the Messages API's, with the key only when there is one", async () => {
  const { url, init } = await read(stream(STOP));
  expect(url).toBe("http://127.0.0.1:4117/v1/messages");
  expect(init?.method).toBe("POST");
  expect(init?.headers).toEqual({
    "content-type": "application/json",
    "anthropic-version": "2026-10-21",
  });
  expect(JSON.parse(String(init?.body))).toEqual({
    model: "claude-opus-5-5",
    max_tokens: 64_000,
    stream: true,
    messages: [{ role: "user", content: "Hello" }],
  });
  const withKey = await read(stream(STOP), { apiKey: "a-key" });
  expect(new Headers(withKey.init?.headers).get("x-api-key")).toBe("a-key");
});

test("an address keeps its path, with or without a slash at its end", async () => {
  for (const address of ["https://example.com/ai", "https://example.com/ai/"])
    expect((await read(stream(STOP), { address })).url).toBe(
      "https://example.com/ai/v1/messages",
    );
});

test("only text is given: thinking, pings and unknown events are passed over", async () => {
  const { pieces, end } = await read(
    stream(
      { type: "message_start" },
      { type: "ping" },
      delta("thinking_delta", { thinking: "Hm" }),
      delta("signature_delta", { signature: "x" }),
      { type: "an_event_of_next_year" },
      text("One"),
      text(" two"),
      ended("end_turn"),
      STOP,
    ),
  );
  expect(pieces).toEqual(["One", " two"]);
  expect(end).toBe("");
});

test("a reply that reached its limit is complete, with a note", async () => {
  const { end } = await read(stream(text("One"), ended("max_tokens"), STOP));
  expect(end).toBe("The reply reached its length limit.");
});

test("a refusal, an error event and an early end are failures", async () => {
  const error = {
    type: "error",
    error: { type: "overloaded_error", message: "Overloaded" },
  };
  for (const [response, message] of [
    [stream(ended("refusal"), STOP), "The model declined to answer this."],
    [stream(text("One"), error), "Overloaded"],
    [
      stream(text("One"), ended("end_turn")),
      "The reply was cut off: the connection closed before it was complete.",
    ],
  ] as const)
    expect((await read(response)).end).toEqual(new Error(message));
});

test("a connection that breaks once the server has answered cuts the reply off, and other failures stay as they are", async () => {
  const broken = (error: Error) =>
    new Response(
      new ReadableStream({
        pull(controller) {
          controller.error(error);
        },
      }),
    );
  const coded = (code: string) =>
    Object.assign(new TypeError("Network request failed: gone"), { code });
  expect((await read(broken(coded("connect")))).end).toEqual(
    new Error(
      "The reply was cut off: the connection closed before it was complete.",
    ),
  );
  for (const error of [
    coded("timeout"),
    new DOMException("Stopped", "AbortError"),
  ])
    expect((await read(broken(error))).end).toBe(error);
});

test("a refused request says what the server said, or its status", async () => {
  const body = JSON.stringify({
    type: "error",
    error: { type: "authentication_error", message: "invalid x-api-key" },
  });
  expect((await read(new Response(body, { status: 401 }))).end).toEqual(
    new Error("invalid x-api-key (HTTP 401)"),
  );
  expect(
    (await read(new Response("<h1>Bad gateway</h1>", { status: 502 }))).end,
  ).toEqual(new Error("HTTP 502"));
});
