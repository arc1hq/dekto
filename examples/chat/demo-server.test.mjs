import { expect, onTestFinished, test } from "vitest";
import { startDemoServer } from "./demo-server.mjs";
import { readReply } from "./src/messages.ts";

// The example's own client against its own server, over loopback and without the pauses.

async function serverAddress() {
  const server = await startDemoServer(0, 0);
  onTestFinished(() => {
    server.close();
    server.closeAllConnections();
  });
  return `http://127.0.0.1:${server.address().port}`;
}

/** Asks `content`; gives the reply's text and its note, or its error. */
async function ask(address, content) {
  let text = "";
  const request = {
    address,
    model: "claude-opus-5-5",
    apiKey: "",
    turns: [{ role: "user", content }],
    signal: new AbortController().signal,
  };
  const end = await readReply(request, (piece) => {
    text += piece;
  }).catch((error) => error);
  return { text, end };
}

test("each canned reply ends as its word says", async () => {
  const address = await serverAddress();
  const hello = await ask(address, "Hello");
  expect(hello.end).toBe("");
  for (const word of ["slow", "long", "limit", "error", "busy", "break"])
    expect(hello.text).toContain(`"${word}"`);
  expect(
    (await ask(address, "A LONG one, please")).text.length,
  ).toBeGreaterThan(5_000);
  expect((await ask(address, "limit")).end).toBe(
    "The reply reached its length limit.",
  );
  expect(await ask(address, "error")).toEqual({
    text: "This reply ends in",
    end: new Error("Overloaded"),
  });
  expect(await ask(address, "busy")).toEqual({
    text: "",
    end: new Error("Overloaded (HTTP 529)"),
  });
  const broken = await ask(address, "break");
  // Node drops what it had not read yet of a connection that broke.
  expect("This reply loses its").toContain(broken.text);
  expect(broken.end).toBeInstanceOf(Error);
});

test("another page and a request that is no question are refused as the API does", async () => {
  const address = await serverAddress();
  expect((await fetch(address)).status).toBe(404);
  const refused = await fetch(`${address}/v1/messages`, {
    method: "POST",
    body: "not JSON",
  });
  expect(refused.status).toBe(400);
  expect(await refused.json()).toMatchObject({
    type: "error",
    error: { type: "invalid_request_error" },
  });
});
