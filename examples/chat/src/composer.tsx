import { Button, TextInput, View, type ViewHandle } from "dekto";
import type { ReactNode, Ref } from "react";
import { PLAIN_BUTTON, useStyles } from "./theme.js";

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
  const styles = useStyles();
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
        style={[styles.field, styles.fill]}
        focusStyle={styles.fieldFocus}
      />
      {replying ? (
        <Button title="Stop" color={PLAIN_BUTTON} onPress={onStop} />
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
