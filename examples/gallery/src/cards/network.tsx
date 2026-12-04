import { Button as NativeButton, Text, TextInput, View } from "dekto";
import { type ReactNode, useRef, useState } from "react";
import { accents, Card, counted, useStyles } from "../kit.js";

/** What the URL field holds until the user edits it. */
const DEFAULT_URL = "https://example.com/";

/** How many characters of the body the card shows. */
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

function describe(outcome: Outcome): string {
  switch (outcome.kind) {
    case "idle":
      return "Idle: nothing is fetched until you press Fetch.";
    case "loading":
      return `Loading ${outcome.url}`;
    case "ok": {
      // A server may send no reason phrase, so statusText can be empty.
      const reason = outcome.statusText ? ` ${outcome.statusText}` : "";
      return `${outcome.status}${reason} · ${counted(outcome.headers, "header")} · ${counted(outcome.bytes, "byte")}`;
    }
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
  // The latest request, for Cancel; Fetch is disabled while one is loading.
  const current = useRef<AbortController | null>(null);

  const start = async () => {
    const controller = new AbortController();
    current.current = controller;
    setOutcome({ kind: "loading", url });
    let next: Outcome;
    try {
      const response = await fetch(url, { signal: controller.signal });
      const body = await response.arrayBuffer();
      let headers = 0;
      response.headers.forEach(() => {
        headers++;
      });
      next = {
        kind: "ok",
        status: response.status,
        statusText: response.statusText,
        headers,
        bytes: body.byteLength,
        preview: preview(body),
      };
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

  const loading = outcome.kind === "loading";
  return (
    <Card number={44} title="Network" accent={accents.scroll}>
      <Text style={styles.caption}>
        fetch through the runner: HTTPS to any host, plain http to loopback
        only. Nothing is fetched until you press Fetch.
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
          disabled={loading}
          onPress={() => {
            void start();
          }}
        />
        {loading ? (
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
    </Card>
  );
}
