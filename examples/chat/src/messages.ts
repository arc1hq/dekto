import { isDektoError } from "@dekto/core";
import { at, textAt } from "./json.js";
import { serverSentEvents } from "./sse.js";

/** One turn of the conversation, as the Messages API takes it. */
export interface Turn {
  readonly role: "user" | "assistant";
  readonly content: string;
}

export interface ReplyRequest {
  readonly address: string;
  readonly model: string;
  /** Sent only when there is one; the demo server needs none. */
  readonly apiKey: string;
  readonly turns: readonly Turn[];
  readonly signal: AbortSignal;
}

/** The most the model may write, its thinking included. A stream has no deadline to fit in. */
const MAX_TOKENS = 64_000;

const CUT_OFF =
  "The reply was cut off: the connection closed before it was complete.";

/** What a server said is wrong, from the JSON the Messages API sends or whatever came. */
async function refusal(response: Response): Promise<Error> {
  const body = await response.text();
  let message = "";
  try {
    message = textAt(JSON.parse(body), "error", "message");
  } catch {
    // Not JSON: a proxy's page, or nothing.
  }
  const status = `HTTP ${response.status}`;
  return new Error(message === "" ? status : `${message} (${status})`);
}

/**
 * Asks the Messages API at `request.address` for the next reply and calls `onText` with each
 * piece of its text. Resolves once the reply is complete, with what the person should know
 * about it, "" when there is nothing. Rejects when it fails, also when the stream ends early.
 */
export async function readReply(
  request: ReplyRequest,
  onText: (piece: string) => void,
): Promise<string> {
  const { address, model, apiKey, turns, signal } = request;
  const base = address.endsWith("/") ? address : `${address}/`;
  const response = await fetch(new URL("v1/messages", base), {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "anthropic-version": "2026-10-21",
      ...(apiKey === "" ? {} : { "x-api-key": apiKey }),
    },
    body: JSON.stringify({
      model,
      max_tokens: MAX_TOKENS,
      stream: true,
      messages: turns,
    }),
    signal,
  });
  try {
    if (!response.ok) throw await refusal(response);
    return await readStream(response, onText);
  } catch (error) {
    // The server had answered, so this is not the "connect" of one that is not there.
    if (isDektoError(error) && error.code === "connect")
      throw new Error(CUT_OFF, { cause: error });
    throw error;
  }
}

/** Reads the events of a reply whose head has arrived, as `readReply` says. */
async function readStream(
  response: Response,
  onText: (piece: string) => void,
): Promise<string> {
  let stopReason = "";
  for await (const data of serverSentEvents(response)) {
    const event: unknown = JSON.parse(data);
    // The API may add events and deltas, so whatever is not named here is no error.
    switch (at(event, "type")) {
      case "content_block_delta":
        // The model's thinking comes as deltas of other types.
        if (at(event, "delta", "type") === "text_delta")
          onText(textAt(event, "delta", "text"));
        break;
      case "message_delta":
        stopReason = textAt(event, "delta", "stop_reason") || stopReason;
        break;
      case "error":
        throw new Error(
          textAt(event, "error", "message") || "The server reported an error.",
        );
      case "message_stop":
        if (stopReason === "refusal")
          throw new Error("The model declined to answer this.");
        return stopReason === "max_tokens"
          ? "The reply reached its length limit."
          : "";
    }
  }
  throw new Error(CUT_OFF);
}
