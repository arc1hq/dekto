import { ActivityIndicator, Button, Text, View } from "dekto";
import { memo, type ReactNode } from "react";
import type { Message } from "./state.js";
import { PLAIN_BUTTON, useStyles } from "./theme.js";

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
  const styles = useStyles();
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
      {onRetry && (
        <Button title="Retry" color={PLAIN_BUTTON} onPress={onRetry} />
      )}
    </View>
  );
});
