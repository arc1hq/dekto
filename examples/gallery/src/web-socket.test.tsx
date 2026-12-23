import { expect, test } from "vitest";
import {
  cardBody,
  compileGallery,
  createGalleryRealm,
  expectQuiet,
  pressCardButton,
  textInputNamed,
  typed,
} from "./gallery.test-helper.js";

const script = await compileGallery();

const TITLE = "53 · WebSocket";
const IDLE = "Idle: nothing connects until you press Connect.";

/** A socket the card opened, whose server is the test. */
class Socket {
  binaryType = "blob";
  readonly sent: unknown[] = [];
  readonly closes: unknown[][] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: ((event: object) => void) | null = null;
  onclose: ((event: { code: number; reason: string }) => void) | null = null;
  constructor(readonly url: string) {}
  send(data: unknown) {
    this.sent.push(data);
  }
  close(...how: unknown[]) {
    this.closes.push(how);
  }
}

/** The card, in the gallery or another bundle with it, and every socket it opened. */
function card(bundle = script) {
  const sockets: Socket[] = [];
  const realm = createGalleryRealm(bundle, {
    globals: {
      WebSocket: class extends Socket {
        constructor(url: string) {
          if (url === "nonsense") throw new SyntaxError("not a URL");
          super(url);
          sockets.push(this);
        }
      },
    },
  });
  const address = textInputNamed(realm.batches, "WebSocket address");
  const message = textInputNamed(realm.batches, "WebSocket message");
  let revision = 0;
  return {
    realm,
    sockets,
    shown: () => cardBody(realm.batches, TITLE),
    press: (label: string) => pressCardButton(realm, TITLE, label),
    type(field: "address" | "message", text: string) {
      const node = field === "address" ? address : message;
      realm.event(typed(node, text, ++revision));
    },
    submit: () =>
      realm.event({ node: message, kind: "submit", priority: "discrete" }),
    /** Lets what a socket's event changed reach the card. */
    tell(tells: (socket: Socket) => void) {
      const socket = sockets.at(-1);
      if (!socket) throw new Error("The card opened no socket");
      tells(socket);
      realm.drain();
    },
  };
}

/** A card whose socket is open. */
function connected() {
  const running = card();
  running.press("Connect");
  running.tell((socket) => socket.onopen?.());
  return running;
}

test("the card starts idle and does not read WebSocket before Connect", () => {
  const realm = createGalleryRealm(script, { trackMissing: true });
  expect(cardBody(realm.batches, TITLE)).toEqual([IDLE]);
  pressCardButton(realm, TITLE, "Send message");
  pressCardButton(realm, TITLE, "Close connection");
  expect(realm.missing).not.toContain("WebSocket");
  pressCardButton(realm, TITLE, "Connect");
  expect(realm.missing).toContain("WebSocket");
  expectQuiet(realm);
});

test("Connect opens the address once, and Send waits until the socket is open", () => {
  const { realm, sockets, shown, press, type, submit, tell } = card();
  type("address", "wss://chat.test/room");
  press("Connect");
  expect(shown()).toEqual(["Connecting"]);
  press("Connect");
  press("Send message");
  submit();
  expect(sockets.map(({ url }) => url)).toEqual(["wss://chat.test/room"]);
  expect(sockets[0]).toMatchObject({ binaryType: "arraybuffer", sent: [] });
  tell((socket) => socket.onopen?.());
  expect(shown()).toEqual(["Open"]);
  press("Send message");
  type("message", "two");
  submit();
  expect(sockets[0]?.sent).toEqual(["hello", "two"]);
  expect(shown()).toEqual(["Open", "→ hello\n→ two"]);
  expectQuiet(realm);
});

test("text shows its first 200 characters on one line and bytes show their count", () => {
  const { realm, shown, tell } = connected();
  // Characters of two code units each, so a cut by units would halve one.
  tell((socket) => socket.onmessage?.({ data: "😀".repeat(250) }));
  tell((socket) => socket.onmessage?.({ data: "{\n  1\n}" }));
  tell((socket) => socket.onmessage?.({ data: new ArrayBuffer(1) }));
  expect(shown()).toEqual(["Open", `← ${"😀".repeat(200)}\n← { 1 }\n← 1 byte`]);
  expectQuiet(realm);
});

test("the last 20 messages stay, whoever sent them", () => {
  const { realm, shown, press, tell } = connected();
  press("Send message");
  const numbers = Array.from({ length: 20 }, (_, index) => `${index + 1}`);
  const told = numbers.map((number) => `← ${number}`);
  for (const data of numbers.slice(0, 19))
    tell((socket) => socket.onmessage?.({ data }));
  expect(shown()[1]?.split("\n")).toEqual(["→ hello", ...told.slice(0, 19)]);
  tell((socket) => socket.onmessage?.({ data: "20" }));
  expect(shown()[1]?.split("\n")).toEqual(told);
  expectQuiet(realm);
});

test("Close sends a code and a reason, and the card shows the server's", () => {
  const { realm, sockets, shown, press, tell } = connected();
  press("Close connection");
  expect(sockets[0]?.closes).toEqual([[1000, "the reader is done"]]);
  expect(shown()).toEqual(["Closing"]);
  press("Close connection");
  press("Send message");
  expect(sockets[0]?.closes).toHaveLength(1);
  expect(sockets[0]?.sent).toEqual([]);
  tell((socket) => socket.onclose?.({ code: 4001, reason: "goodbye" }));
  expect(shown()).toEqual(["Closed: 4001 · goodbye"]);
  expectQuiet(realm);
});

test("a failure shows its code and its message, and the next connection starts afresh", () => {
  const { realm, sockets, shown, press, tell } = connected();
  tell((socket) => socket.onmessage?.({ data: "last words" }));
  tell((socket) => {
    socket.onerror?.({ code: "connect", message: "WebSocket failed: gone" });
    socket.onclose?.({ code: 1006, reason: "" });
  });
  const failed = "Closed: 1006 · WebSocket failed: gone (code connect)";
  expect(shown()).toEqual([failed, "← last words"]);
  press("Connect");
  expect(sockets).toHaveLength(2);
  expect(shown()).toEqual(["Connecting"]);
  tell((socket) => socket.onclose?.({ code: 1005, reason: "" }));
  expect(shown()).toEqual(["Closed: 1005"]);
  expectQuiet(realm);
});

test("an address that is no URL is an error on the card and can be corrected", () => {
  const { realm, sockets, shown, press, type } = card();
  type("address", "nonsense");
  press("Connect");
  expect(shown()).toEqual(["Not connected: SyntaxError: not a URL"]);
  type("address", "ws://localhost/");
  press("Connect");
  expect(sockets).toHaveLength(1);
  expect(shown()).toEqual(["Connecting"]);
  expectQuiet(realm);
});

test("the card closes its socket when it goes away", async () => {
  const { realm, sockets, press } = card(
    await compileGallery({
      entry: `
        import { render } from "@dekto/core";
        import { useState } from "react";
        import { WebSocketSection } from "./cards/web-socket.js";
        function Page() {
          const [shown, setShown] = useState(true);
          globalThis.leave = () => setShown(false);
          return shown ? <WebSocketSection /> : null;
        }
        render(<Page />);`,
    }),
  );
  press("Connect");
  expect(sockets[0]?.closes).toEqual([]);
  (realm.globals.leave as () => void)();
  realm.drain();
  expect(sockets[0]?.closes).toHaveLength(1);
  expectQuiet(realm);
});
