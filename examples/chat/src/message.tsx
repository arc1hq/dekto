import { ActivityIndicator, Button, StyleSheet, Text, View } from "@dekto/core";
import { memo, type ReactNode } from "react";
import type { Message } from "./state.js";

const styles = StyleSheet.create({
  question: {
    alignSelf: "flex-end",
    maxWidth: "80%",
    paddingHorizontal: 12,
    paddingVertical: 8,
    borderRadius: 12,
    backgroundColor: "fill",
  },
  reply: { gap: 6, alignItems: "flex-start" },
  text: { fontSize: 14, lineHeight: 21 },
  note: { fontSize: 12, color: "secondaryLabel" },
  failed: { fontSize: 12, color: "destructive" },
});

interface MessageViewProps {
  readonly message: Message;
  /** Given to a reply that can be asked for again. */
  readonly onRetry: (() => void) | undefined;
}

/** One message. Memoised, so a piece of a reply renders that reply and no other message. */
export const MessageView = memo(function MessageView({
  message,
  onRetry,
}: MessageViewProps): ReactNode {
  const { role, text, status, note } = message;
  if (role === "user")
    return (
      <View style={styles.question} accessibilityLabel="You">
        <Text selectable style={styles.text}>
          {text}
        </Text>
      </View>
    );
  const ended = status === "stopped" ? "Stopped." : note;
  return (
    <View style={styles.reply} accessibilityLabel="Reply">
      {text !== "" && (
        <Text selectable style={styles.text}>
          {text}
        </Text>
      )}
      {text === "" && status === "arriving" && (
        <ActivityIndicator accessibilityLabel="Waiting for the reply" />
      )}
      {ended !== "" && (
        <Text
          selectable
          accessibilityLiveRegion="polite"
          style={status === "failed" ? styles.failed : styles.note}
        >
          {ended}
        </Text>
      )}
      {onRetry && <Button title="Retry" onPress={onRetry} />}
    </View>
  );
});
