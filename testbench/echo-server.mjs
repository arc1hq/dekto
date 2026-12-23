// A WebSocket server that sends every message back, for the gallery's card 53. It needs Node
// only and answers this machine only. The text "close" makes it close the connection with a
// code of its own, and "drop" makes it end the connection without a word.
//
//   node echo-server.mjs [port]
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";

/** The port in the card's default address. */
export const PORT = 4118;

/** First bytes of whole frames (RFC 6455 §5.2). */
const TEXT = 0x81;
const CLOSE = 0x88;
const PING = 0x89;
const PONG = 0x8a;

/** What a server adds to the client's key before it hashes the two (RFC 6455 §1.3). */
const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/**
 * The frame `bytes` starts with, without its mask, and the bytes after it, or undefined while
 * a part of it is missing.
 */
function firstFrame(bytes) {
  if (bytes.length < 2) return undefined;
  const short = bytes[1] & 0x7f;
  const mask = short === 127 ? 10 : short === 126 ? 4 : 2;
  const start = mask + 4;
  if (bytes.length < start) return undefined;
  let length = short;
  if (short === 126) length = bytes.readUInt16BE(2);
  if (short === 127) length = Number(bytes.readBigUInt64BE(2));
  const end = start + length;
  if (bytes.length < end) return undefined;
  return {
    firstByte: bytes[0],
    payload: bytes
      .subarray(start, end)
      .map((byte, index) => byte ^ bytes[mask + (index % 4)]),
    rest: bytes.subarray(end),
  };
}

/** A server's frame, which has no mask. */
function frame(firstByte, payload) {
  const { length } = payload;
  if (length < 126)
    return Buffer.concat([Buffer.from([firstByte, length]), payload]);
  const head = Buffer.alloc(length > 0xffff ? 10 : 4);
  head[0] = firstByte;
  if (length > 0xffff) {
    head[1] = 127;
    head.writeBigUInt64BE(BigInt(length), 2);
  } else {
    head[1] = 126;
    head.writeUInt16BE(length, 2);
  }
  return Buffer.concat([head, payload]);
}

/** Sends back each frame of `socket` as it comes, so a message in pieces stays in pieces. */
function echo(socket) {
  let unread = Buffer.alloc(0);
  let closing = false;
  const answer = (firstByte, payload) => {
    if (firstByte === PONG) return;
    if (firstByte === PING) return void socket.write(frame(PONG, payload));
    if (firstByte === CLOSE) {
      // The client's answer to our own close needs none.
      if (!closing) socket.write(frame(CLOSE, payload));
      return void socket.end();
    }
    const text = firstByte === TEXT ? payload.toString() : "";
    if (text === "drop") return void socket.destroy();
    if (text !== "close") return void socket.write(frame(firstByte, payload));
    closing = true;
    const code = Buffer.alloc(2);
    code.writeUInt16BE(4000);
    socket.write(frame(CLOSE, Buffer.concat([code, Buffer.from("as asked")])));
  };
  socket.on("data", (bytes) => {
    unread = Buffer.concat([unread, bytes]);
    for (
      let next = firstFrame(unread);
      next !== undefined && socket.writable;
      next = firstFrame(unread)
    ) {
      unread = next.rest;
      answer(next.firstByte, next.payload);
    }
  });
  // The app's process ended, or its connection broke.
  socket.on("error", () => socket.destroy());
}

/** Starts the server on 127.0.0.1 and gives it once it listens. Port 0 takes a free one. */
export function startEchoServer(port = PORT) {
  const server = createServer((_request, response) =>
    response.writeHead(426).end("This server speaks WebSocket only.\n"),
  );
  server.on("upgrade", (request, socket) => {
    const accept = createHash("sha1")
      .update(request.headers["sec-websocket-key"] + GUID)
      .digest("base64");
    socket.write(
      `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
    );
    echo(socket);
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => resolve(server));
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const server = await startEchoServer(Number(process.argv[2] ?? PORT));
  console.log(
    `The echo server answers at ws://127.0.0.1:${server.address().port}`,
  );
}
