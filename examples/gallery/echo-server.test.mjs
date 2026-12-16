import { expect, onTestFinished, test } from "vitest";
import { PORT, startEchoServer } from "./echo-server.mjs";
import {
  cardBody,
  compileGallery,
  createGalleryRealm,
  creates,
  expectQuiet,
  galleryCard,
  pressCardButton,
  textInputNamed,
  typed,
} from "./src/gallery.test-helper.ts";

// Node's own WebSocket client against the server, over loopback, and the card through it.

/** An open socket to a server of its own, with its next message and its end as promises. */
async function connected() {
  const server = await startEchoServer(0);
  onTestFinished(() => void server.close());
  const socket = new WebSocket(`ws://127.0.0.1:${server.address().port}/`);
  socket.binaryType = "arraybuffer";
  const next = (type) =>
    new Promise((resolve) => {
      socket.addEventListener(type, resolve, { once: true });
    });
  const closed = next("close").then(({ code, reason, wasClean }) => ({
    code,
    reason,
    wasClean,
  }));
  await next("open");
  return {
    socket,
    closed,
    /** What comes back for `data`. */
    async echoOf(data) {
      const message = next("message");
      socket.send(data);
      return (await message).data;
    },
  };
}

test("every message comes back as it was, in each length a frame can write", async () => {
  const { socket, closed, echoOf } = await connected();
  for (const length of [0, 1, 125, 126, 65_535, 65_536, 1_000_000]) {
    const text = "é".repeat(length / 2) + "a".repeat(length % 2);
    expect((await echoOf(text)) === text, `text of ${length} bytes`).toBe(true);
    const bytes = new Uint8Array(length).map((_, index) => index);
    const back = new Uint8Array(await echoOf(bytes));
    expect(Buffer.compare(back, bytes), `${length} bytes`).toBe(0);
  }
  socket.close(3001, "done");
  expect(await closed).toEqual({ code: 3001, reason: "done", wasClean: true });
});

test("the text close ends the connection with the server's own code", async () => {
  const { socket, closed } = await connected();
  socket.send("close");
  expect(await closed).toEqual({
    code: 4000,
    reason: "as asked",
    wasClean: true,
  });
});

test("the text drop ends the connection without a close", async () => {
  const { socket, closed } = await connected();
  socket.send("drop");
  expect(await closed).toMatchObject({ code: 1006, wasClean: false });
});

test("a request that asks for no WebSocket is refused", async () => {
  const server = await startEchoServer(0);
  onTestFinished(() => void server.close());
  const response = await fetch(`http://127.0.0.1:${server.address().port}/`);
  expect(response.status).toBe(426);
  expect(await response.text()).toContain("WebSocket only");
});

test("card 53 talks to the server its text names", async () => {
  const server = await startEchoServer(0);
  onTestFinished(() => void server.close());
  const title = "53 · WebSocket";
  const realm = createGalleryRealm(await compileGallery(), {
    globals: { WebSocket },
  });
  const until = async (texts) => {
    const wanted = JSON.stringify(texts);
    while (JSON.stringify(cardBody(realm.batches, title)) !== wanted) {
      await new Promise((resolve) => setImmediate(resolve));
      realm.drain();
    }
  };
  const address = textInputNamed(realm.batches, "WebSocket address");
  const field = creates(realm).find(({ id }) => id === address);
  expect(field?.kind.text_input?.value).toBe(`ws://127.0.0.1:${PORT}/`);
  expect(galleryCard(realm.batches, title).texts[1]).toContain(
    "node examples/gallery/echo-server.mjs",
  );
  realm.event(typed(address, `ws://127.0.0.1:${server.address().port}/`, 1));
  pressCardButton(realm, title, "Connect");
  await until(["Open"]);
  pressCardButton(realm, title, "Send message");
  await until(["Open", "→ hello\n← hello"]);
  const message = textInputNamed(realm.batches, "WebSocket message");
  realm.event(typed(message, "close", 1));
  pressCardButton(realm, title, "Send message");
  await until(["Closed: 4000 · as asked", "→ hello\n← hello\n→ close"]);
  expectQuiet(realm);
});
