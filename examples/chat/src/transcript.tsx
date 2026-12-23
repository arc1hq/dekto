import {
  Button,
  List,
  type ListHandle,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, type RefObject, useState } from "react";
import { MessageView } from "./message.js";
import type { Message } from "./state.js";

const styles = StyleSheet.create({
  fill: { flex: 1, minWidth: 0, minHeight: 0 },
  empty: {
    margin: 20,
    fontSize: 14,
    color: "secondaryLabel",
    textAlign: "center",
  },
  message: { paddingHorizontal: 20, paddingVertical: 8 },
  jump: {
    position: "absolute",
    left: 0,
    right: 0,
    bottom: 12,
    alignItems: "center",
  },
  // The button floats over text, and its face is translucent while the window is not key.
  // The radius is the button's own.
  backing: { borderRadius: 6, backgroundColor: "windowBackground" },
});

interface TranscriptProps {
  readonly messages: readonly Message[];
  readonly onRetry: () => void;
  /** The app scrolls to a message it sends. */
  readonly scroll: RefObject<ListHandle | null>;
}

/** One conversation. The app gives it a key, so each conversation opens at its end. */
export function Transcript(props: TranscriptProps): ReactNode {
  const { messages, onRetry, scroll } = props;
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
          <View style={styles.backing}>
            <Button
              title="Jump to latest"
              variant="accent"
              onPress={() => scroll.current?.scrollToEnd()}
            />
          </View>
        </View>
      )}
    </View>
  );
}
