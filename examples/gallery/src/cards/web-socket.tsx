import {
  Button as NativeButton,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { accents, Card, counted, useStyles } from "../kit.js";

/** Where examples/gallery/echo-server.mjs listens, unless it is told another port. */
const DEFAULT_ADDRESS = "ws://127.0.0.1:4118/";

/** How many messages the card keeps, those of both sides together. */
const KEPT_MESSAGES = 20;

/** How many characters of one message it shows: a message can be 16 MiB long. */
const SHOWN_CHARACTERS = 200;

const socketStyles = StyleSheet.create({
  log: { height: 120, borderWidth: 1, borderColor: accents.scroll },
  lines: { padding: 6 },
});

/** What the card says while there is a socket. Without one it says how the last one ended. */
const STAGES = {
  connecting: "Connecting",
  open: "Open",
  closing: "Closing",
} as const;

/** What a message holds, on one line. */
function shown(data: string | ArrayBuffer): string {
  if (typeof data !== "string") return counted(data.byteLength, "byte");
  // A character is at most two code units, so no more of a long text is taken apart.
  const units = data.slice(0, 2 * SHOWN_CHARACTERS).replace(/\s+/g, " ");
  return Array.from(units).slice(0, SHOWN_CHARACTERS).join("");
}

/**
 * A WebSocket to a server of the reader's own. Nothing here touches `WebSocket` before Connect
 * is pressed: its code loads when the global is first read.
 */
export function WebSocketSection(): ReactNode {
  const styles = useStyles();
  const [address, setAddress] = useState(DEFAULT_ADDRESS);
  const [draft, setDraft] = useState("hello");
  const [stage, setStage] = useState<keyof typeof STAGES | undefined>();
  const [ended, setEnded] = useState(
    "Idle: nothing connects until you press Connect.",
  );
  const [messages, setMessages] = useState<readonly string[]>([]);
  const current = useRef<WebSocket | null>(null);
  // A socket outlives the component that opened it, unless that closes it.
  useEffect(() => () => current.current?.close(), []);

  const log = (message: string) =>
    setMessages((all) => [...all, message].slice(-KEPT_MESSAGES));

  const connect = () => {
    let socket: WebSocket;
    try {
      socket = new WebSocket(address);
    } catch (error) {
      setEnded(`Not connected: ${String(error)}`);
      return;
    }
    // Else a message in bytes comes as a Blob.
    socket.binaryType = "arraybuffer";
    current.current = socket;
    setStage("connecting");
    setMessages([]);
    let failure = "";
    socket.onopen = () => setStage("open");
    socket.onmessage = (event) => log(`← ${shown(event.data)}`);
    // A close always follows it.
    socket.onerror = (event) => {
      if ("code" in event && "message" in event)
        failure = ` · ${event.message} (code ${event.code})`;
    };
    socket.onclose = ({ code, reason }) => {
      setStage(undefined);
      setEnded(`Closed: ${code}${reason && ` · ${reason}`}${failure}`);
    };
  };

  const send = () => {
    if (stage !== "open") return;
    current.current?.send(draft);
    log(`→ ${shown(draft)}`);
  };

  return (
    <Card number={53} title="WebSocket" accent={accents.scroll}>
      <Text style={styles.caption}>
        wss to any host, ws to this machine only. Start a server with "node
        examples/gallery/echo-server.mjs": it sends back what it gets. Send it
        "close" and it closes with a code of its own, or "drop" and it hangs up.
      </Text>
      <TextInput
        value={address}
        onChangeText={setAddress}
        accessibilityLabel="WebSocket address"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Connect"
          disabled={stage !== undefined}
          onPress={connect}
        />
        <NativeButton
          title="Close connection"
          disabled={stage === undefined || stage === "closing"}
          onPress={() => {
            current.current?.close(1000, "the reader is done");
            setStage("closing");
          }}
        />
      </View>
      <TextInput
        value={draft}
        onChangeText={setDraft}
        onSubmit={send}
        accessibilityLabel="WebSocket message"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <NativeButton
        title="Send message"
        disabled={stage !== "open"}
        onPress={send}
      />
      <Text>{stage === undefined ? ended : STAGES[stage]}</Text>
      {messages.length > 0 ? (
        <ScrollView
          stickToEnd
          style={socketStyles.log}
          contentContainerStyle={socketStyles.lines}
        >
          <Text style={styles.caption}>{messages.join("\n")}</Text>
        </ScrollView>
      ) : null}
    </Card>
  );
}
