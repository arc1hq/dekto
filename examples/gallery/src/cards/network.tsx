import { Button as NativeButton, Text, TextInput, View } from "@dekto/core";
import { type ReactNode, useRef, useState } from "react";
import { accents, Card, counted, useStyles } from "../kit.js";

/** What the URL field holds until the user edits it. */
const DEFAULT_URL = "https://example.com/";

/** How many characters of the body the card shows: its first, or a stream's latest. */
const PREVIEW_CHARACTERS = 200;

/**
 * The most bytes PREVIEW_CHARACTERS characters take in UTF-8, so the preview decodes a
 * prefix of the body, not a 16 MiB one.
 */
const PREVIEW_BYTES = PREVIEW_CHARACTERS * 4;

type Outcome =
  | { readonly kind: "idle" }
  | { readonly kind: "loading"; readonly url: string }
  | {
      readonly kind: "ok";
      readonly status: number;
      readonly statusText: string;
      readonly headers: number;
      readonly bytes: number;
      readonly preview: string;
    }
  | {
      readonly kind: "stream";
      readonly over: boolean;
      readonly status: number;
      readonly bytes: number;
      readonly latest: string;
    }
  | { readonly kind: "error"; readonly message: string; readonly code: string }
  | { readonly kind: "cancelled" };

/**
 * A property of a rejection as text, or `fallback`. Read by name: a rejection can come
 * from another realm, where `instanceof Error` is false.
 */
function field(error: unknown, name: string, fallback: string): string {
  if (typeof error !== "object" || error === null || !(name in error))
    return fallback;
  return String(Reflect.get(error, name));
}

/** The first PREVIEW_CHARACTERS characters of the UTF-8 `body`. */
function preview(body: ArrayBuffer): string {
  // `stream` holds back a sequence the prefix cuts, so no replacement character ends it.
  const prefix = new TextDecoder().decode(
    new Uint8Array(body, 0, Math.min(body.byteLength, PREVIEW_BYTES)),
    { stream: true },
  );
  return Array.from(prefix).slice(0, PREVIEW_CHARACTERS).join("");
}

/** The last PREVIEW_CHARACTERS characters of `text`. */
function ending(text: string): string {
  // A character is at most two code units, so no more of `text` is taken apart.
  const units = text.slice(-2 * PREVIEW_CHARACTERS);
  return Array.from(units).slice(-PREVIEW_CHARACTERS).join("");
}

/** Reads the whole body at once. */
const readWhole = async (response: Response): Promise<Outcome> => {
  const body = await response.arrayBuffer();
  let headers = 0;
  response.headers.forEach(() => {
    headers++;
  });
  return {
    kind: "ok",
    status: response.status,
    statusText: response.statusText,
    headers,
    bytes: body.byteLength,
    preview: preview(body),
  };
};

/** Reads the body as it arrives and gives `show` what there is after each chunk. */
const readStream = async (
  response: Response,
  show: (outcome: Outcome) => void,
): Promise<Outcome> => {
  const { status } = response;
  const decoder = new TextDecoder();
  let bytes = 0;
  let latest = "";
  show({ kind: "stream", over: false, status, bytes, latest });
  // A response such as a 204 has no body.
  for await (const chunk of response.body ?? []) {
    bytes += chunk.byteLength;
    latest = ending(latest + decoder.decode(chunk, { stream: true }));
    show({ kind: "stream", over: false, status, bytes, latest });
  }
  // What is left of a character that the body's end cut off.
  latest = ending(latest + decoder.decode());
  return { kind: "stream", over: true, status, bytes, latest };
};

function describe(outcome: Outcome): string {
  switch (outcome.kind) {
    case "idle":
      return "Idle: nothing is fetched until you press Fetch or Stream.";
    case "loading":
      return `Loading ${outcome.url}`;
    case "ok": {
      // A server may send no reason phrase, so statusText can be empty.
      const reason = outcome.statusText ? ` ${outcome.statusText}` : "";
      return `${outcome.status}${reason} · ${counted(outcome.headers, "header")} · ${counted(outcome.bytes, "byte")}`;
    }
    case "stream":
      return `${outcome.status} · ${counted(outcome.bytes, "byte")} ${outcome.over ? "streamed" : "so far"}`;
    case "error":
      return `Error: ${outcome.message} (code ${outcome.code})`;
    case "cancelled":
      return "Cancelled: the request was aborted.";
  }
}

export function NetworkSection(): ReactNode {
  const styles = useStyles();
  const [url, setUrl] = useState(DEFAULT_URL);
  const [outcome, setOutcome] = useState<Outcome>({ kind: "idle" });
  // The latest request, for Cancel; Fetch and Stream are disabled while one runs.
  const current = useRef<AbortController | null>(null);

  const start = async (read: typeof readStream) => {
    const controller = new AbortController();
    current.current = controller;
    setOutcome({ kind: "loading", url });
    let next: Outcome;
    try {
      const response = await fetch(url, { signal: controller.signal });
      next = await read(response, setOutcome);
    } catch (error) {
      next = controller.signal.aborted
        ? { kind: "cancelled" }
        : {
            kind: "error",
            message: field(error, "message", String(error)),
            code: field(error, "code", "none"),
          };
    }
    setOutcome(next);
  };

  const running =
    outcome.kind === "loading" || (outcome.kind === "stream" && !outcome.over);
  return (
    <Card number={44} title="Network" accent={accents.scroll}>
      <Text style={styles.caption}>
        fetch through the runner: HTTPS to any host, plain http to loopback
        only. Nothing is fetched until you press a button. Stream shows the body
        as it arrives.
      </Text>
      <TextInput
        value={url}
        onChangeText={setUrl}
        accessibilityLabel="Fetch URL"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Fetch"
          disabled={running}
          onPress={() => {
            void start(readWhole);
          }}
        />
        <NativeButton
          title="Stream"
          disabled={running}
          onPress={() => {
            void start(readStream);
          }}
        />
        {running ? (
          <NativeButton
            title="Cancel"
            onPress={() => current.current?.abort()}
          />
        ) : null}
      </View>
      <Text>{describe(outcome)}</Text>
      {outcome.kind === "ok" ? (
        <Text style={styles.caption}>{outcome.preview}</Text>
      ) : null}
      {outcome.kind === "stream" ? (
        <Text style={styles.caption}>{outcome.latest}</Text>
      ) : null}
    </Card>
  );
}
