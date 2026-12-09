import {
  Button as NativeButton,
  type NotificationContent,
  type NotificationPermission,
  type NotificationResponse,
  Notifications,
  Text,
  useNotificationResponse,
  View,
} from "dekto";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

/** The id every "Post replace" press reuses, so each one replaces the last. */
const REPLACE_ID = "gallery-replace";

/**
 * A rejection's `code` as text. Read by name: a rejection can come from another realm,
 * where `instanceof Error` is false.
 */
function codeOf(error: unknown): string {
  return typeof error === "object" && error !== null && "code" in error
    ? String(error.code)
    : "unknown";
}

/** The card's line for the latest click, its id and data as JSON shows them. */
function describeClick(response: NotificationResponse | null): string {
  if (response === null) return "Last click: none";
  return `Last click: ${JSON.stringify({ id: response.id, data: response.data })}`;
}

export function NotificationsSection(): ReactNode {
  const styles = useStyles();
  const [permission, setPermission] = useState<NotificationPermission | null>(
    null,
  );
  const [posted, setPosted] = useState("none");
  const [click, setClick] = useState<NotificationResponse | null>(null);
  const [error, setError] = useState("none");
  // Numbers each post, so a banner and the click it brings back are told apart.
  const count = useRef(0);

  const fail = (reason: unknown) => setError(codeOf(reason));

  useEffect(() => {
    // Never prompts; a bare runner resolves "unavailable".
    Notifications.getPermission().then(setPermission, (reason: unknown) =>
      setError(codeOf(reason)),
    );
  }, []);

  useNotificationResponse(setClick);

  const post = (content: NotificationContent) => {
    setPosted("pending");
    Notifications.post(content).then(setPosted, (reason: unknown) => {
      setPosted("refused");
      fail(reason);
    });
  };

  return (
    <Card number={47} title="Notifications" accent={accents.controls}>
      <Text style={styles.caption}>
        macOS notifications. Nothing is asked until you press Request
        permission, and a post never asks.
      </Text>
      <Text>{`Permission: ${permission ?? "checking"}`}</Text>
      {permission === "unavailable" ? (
        <Text style={styles.caption}>
          Unavailable: notifications need a packaged .app. A bare runner (pnpm
          gallery, or dekto dev without its Dev.app wrapper) has no app identity
          for macOS to notify as.
        </Text>
      ) : null}
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Request permission"
          onPress={() => {
            // Prompts only while undetermined; otherwise reads the answer again.
            Notifications.requestPermission().then(setPermission, fail);
          }}
        />
        <NativeButton
          title="Post"
          onPress={() => {
            count.current++;
            post({
              title: "Dekto gallery",
              subtitle: "Notifications card",
              body: `Post ${count.current}: click it and the card shows its id and data.`,
              data: `post-${count.current}`,
              sound: true,
            });
          }}
        />
        <NativeButton
          title="Post replace"
          onPress={() => {
            count.current++;
            post({
              title: "Dekto gallery",
              subtitle: "Replace",
              body: `Replacement ${count.current}: each press replaces the one before.`,
              id: REPLACE_ID,
              data: `replace-${count.current}`,
            });
          }}
        />
      </View>
      <Text>{`Last post: ${posted}`}</Text>
      <Text>{describeClick(click)}</Text>
      <Text>{`Last error: ${error}`}</Text>
    </Card>
  );
}
