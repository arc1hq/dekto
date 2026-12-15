// A stand-in for the Messages API with canned replies, so that the chat example runs without
// an account. It needs Node only, answers this machine only, and logs nothing it is sent.
//
//   node demo-server.mjs [port]
import { createServer } from "node:http";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";

/** The port in the example's default address. */
export const PORT = 4117;

const HELP = `This is the demo server, so the reply is canned. A word in your message picks another one:

- "slow" writes a word at a time, long enough to press Stop or to quit
- "long" writes more than the window holds
- "limit" ends at the length limit
- "error" reports an error after a few words
- "busy" refuses the request
- "break" loses the connection in the middle

Anything else gets this text.`;

const PARAGRAPH =
  "A conversation is kept on this computer, one entry for each, and a reply is drawn as it arrives. Only the message that grows is drawn again. ";

const pieces = (text) => text.match(/\S+\s*/g) ?? [];

/** The canned replies by the word that asks for them: what is said, and the pause between. */
const REPLIES = {
  slow: { pieces: pieces(PARAGRAPH.repeat(3)), pause: 250 },
  long: { pieces: pieces(`${PARAGRAPH}\n\n`.repeat(40)), pause: 5 },
  limit: { pieces: pieces(PARAGRAPH), pause: 30, stop: "max_tokens" },
  error: { pieces: pieces("This reply ends in"), pause: 100, end: "error" },
  busy: { pieces: [], pause: 0, end: "busy" },
  break: { pieces: pieces("This reply loses its"), pause: 100, end: "break" },
};
const DEFAULT = { pieces: pieces(HELP), pause: 25 };

/** The error object the API sends, as a body and as an event. */
const errorOf = (type, message) => ({
  type: "error",
  error: { type, message },
});

/** The text of the last message, whether it is a string or a list of blocks. */
function lastText(body) {
  const content = body?.messages?.at?.(-1)?.content;
  if (typeof content === "string") return content;
  return Array.isArray(content)
    ? content.map((block) => block?.text ?? "").join(" ")
    : undefined;
}

async function bodyOf(request) {
  let text = "";
  for await (const chunk of request.setEncoding("utf8")) text += chunk;
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

async function answer(request, response, pace) {
  const refuse = (status, type, message) =>
    response
      .writeHead(status, { "content-type": "application/json" })
      .end(JSON.stringify(errorOf(type, message)));
  if (request.method !== "POST" || request.url !== "/v1/messages")
    return refuse(404, "not_found_error", "The demo server has no such page");
  const body = await bodyOf(request);
  const question = lastText(body);
  if (question === undefined || body.stream !== true)
    return refuse(
      400,
      "invalid_request_error",
      "Send messages with stream: true",
    );
  const words = question.toLowerCase().match(/[a-z]+/g) ?? [];
  const word = words.find((word) => Object.hasOwn(REPLIES, word));
  const reply = word === undefined ? DEFAULT : REPLIES[word];
  if (reply.end === "busy")
    return refuse(529, "overloaded_error", "Overloaded");

  // Gone when the app presses Stop or quits.
  const gone = new AbortController();
  response.on("close", () => gone.abort());
  response.writeHead(200, { "content-type": "text/event-stream" });
  const pause = async (milliseconds) => {
    if (pace > 0)
      await wait(pace * milliseconds, undefined, { signal: gone.signal });
  };
  const send = (event) =>
    response.write(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`);
  const delta = (index, delta) =>
    send({ type: "content_block_delta", index, delta });

  send({
    type: "message_start",
    message: {
      id: "msg_demo",
      type: "message",
      role: "assistant",
      model: body.model,
      content: [],
      stop_reason: null,
      stop_sequence: null,
      usage: { input_tokens: 1, output_tokens: 1 },
    },
  });
  // The model thinks first, which the API shows as a block without text.
  send({
    type: "content_block_start",
    index: 0,
    content_block: { type: "thinking", thinking: "", signature: "" },
  });
  send({ type: "ping" });
  await pause(300);
  delta(0, { type: "signature_delta", signature: "demo" });
  send({ type: "content_block_stop", index: 0 });
  send({
    type: "content_block_start",
    index: 1,
    content_block: { type: "text", text: "" },
  });
  for (const text of reply.pieces) {
    await pause(reply.pause);
    delta(1, { type: "text_delta", text });
  }
  if (reply.end === "break") {
    // Node sends what was written only after this turn, and drops it if the end comes first.
    await wait(1);
    return response.destroy();
  }
  if (reply.end === "error") {
    send(errorOf("overloaded_error", "Overloaded"));
    return response.end();
  }
  send({ type: "content_block_stop", index: 1 });
  send({
    type: "message_delta",
    delta: { stop_reason: reply.stop ?? "end_turn", stop_sequence: null },
    usage: { output_tokens: reply.pieces.length },
  });
  send({ type: "message_stop" });
  return response.end();
}

/**
 * Starts the server on 127.0.0.1 and gives it once it listens. Port 0 takes a free one, and
 * `pace` multiplies every pause: a test passes 0.
 */
export function startDemoServer(port = PORT, pace = 1) {
  const server = createServer((request, response) => {
    answer(request, response, pace).catch((error) => {
      // A wait ends this way when the app closed the connection.
      if (error.name !== "AbortError") response.destroy(error);
    });
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => resolve(server));
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const server = await startDemoServer(Number(process.argv[2] ?? PORT));
  console.log(
    `The demo server answers at http://127.0.0.1:${server.address().port}`,
  );
}
