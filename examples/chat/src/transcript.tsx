import { Button, List, type ListHandle, Text, View } from "dekto";
import { type ReactNode, type RefObject, useState } from "react";
import { MessageView } from "./message.js";
import type { Message } from "./state.js";
import { useStyles } from "./theme.js";

interface TranscriptProps {
  readonly messages: readonly Message[];
  readonly onRetry: () => void;
  /** The app scrolls to a message it sends. */
  readonly scroll: RefObject<ListHandle | null>;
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
      {messages.length === 0 ? (
        <Text style={styles.empty}>Ask something to start.</Text>
      ) : (
        <List
          ref={scroll}
          windowed
          stickToEnd
          onAtEndChange={setAtEnd}
          style={styles.fill}
          accessibilityLabel="Transcript"
          data={messages}
          keyExtractor={(message) => message.id}
          estimatedItemExtent={80}
          renderItem={({ item }) => (
            <View style={styles.message}>
              <MessageView
                message={item}
                onRetry={item === retried ? onRetry : undefined}
              />
            </View>
          )}
        />
      )}
      {!atEnd && (
        <View style={styles.jump}>
          <Button
            title="Jump to latest"
            // It floats over the text, which the grey face would let through.
            variant="accent"
            onPress={() => scroll.current?.scrollToEnd()}
          />
        </View>
      )}
    </View>
  );
}
