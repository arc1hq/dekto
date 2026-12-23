import {
  Button,
  StyleSheet,
  TextInput,
  View,
  type ViewHandle,
} from "@dekto/core";
import type { ReactNode, Ref } from "react";

const styles = StyleSheet.create({
  composer: {
    flexDirection: "row",
    alignItems: "flex-end",
    gap: 8,
    paddingHorizontal: 20,
    paddingBottom: 16,
    paddingTop: 8,
  },
  field: { flex: 1, minWidth: 0 },
});

interface ComposerProps {
  readonly draft: string;
  readonly replying: boolean;
  readonly onDraft: (text: string) => void;
  readonly onSend: () => void;
  readonly onStop: () => void;
  /** The field, for the app to focus. */
  readonly ref: Ref<ViewHandle>;
}

/** Enter sends and Shift+Enter breaks the line. */
export function Composer(props: ComposerProps): ReactNode {
  const { draft, replying, onDraft, onSend, onStop, ref } = props;
  return (
    <View style={styles.composer}>
      <TextInput
        ref={ref}
        autoFocus
        multiline
        maxNumberOfLines={8}
        submitBehavior="submit"
        value={draft}
        onChangeText={onDraft}
        onSubmit={onSend}
        placeholder="Message"
        accessibilityLabel="Message"
        style={styles.field}
      />
      {replying ? (
        <Button title="Stop" onPress={onStop} />
      ) : (
        <Button
          title="Send"
          variant="accent"
          disabled={draft.trim() === ""}
          onPress={onSend}
        />
      )}
    </View>
  );
}
