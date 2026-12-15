import { Button, ScrollView, type ScrollViewHandle, Text, View } from "dekto";
import { type ReactNode, type RefObject, useState } from "react";
import { MessageView } from "./message.js";
import type { Message } from "./state.js";
import { useStyles } from "./theme.js";

interface TranscriptProps {
  readonly messages: readonly Message[];
  readonly onRetry: () => void;
  /** The app scrolls to a message it sends. */
  readonly scroll: RefObject<ScrollViewHandle | null>;
}

/** One conversation. The app gives it a key, so each conversation opens at its end. */
export function Transcript(props: TranscriptProps): ReactNode {
  const { messages, onRetry, scroll } = props;
  const styles = useStyles();
  const [atEnd, setAtEnd] = useState(true);
  const last = messages.at(-1);
  const retried =
    last?.status === "failed" || last?.status === "stopped" ? last : undefined;
  return (
    <View style={styles.fill}>
      <ScrollView
        ref={scroll}
        stickToEnd
        onAtEndChange={setAtEnd}
        style={styles.fill}
        contentContainerStyle={styles.transcript}
        accessibilityLabel="Transcript"
      >
        {messages.length === 0 && (
          <Text style={styles.empty}>Ask something to start.</Text>
        )}
        {messages.map((message) => (
          <MessageView
            key={message.id}
            message={message}
            onRetry={message === retried ? onRetry : undefined}
          />
        ))}
      </ScrollView>
      {!atEnd && (
        <View style={styles.jump}>
          <Button
            title="Jump to latest"
            onPress={() => scroll.current?.scrollToEnd({ animated: true })}
          />
        </View>
      )}
    </View>
  );
}
