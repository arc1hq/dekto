import { Button, TextInput, View, type ViewHandle } from "dekto";
import { type ReactNode, type Ref, useRef } from "react";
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
  // Whether an input method still composes, as Japanese and Chinese ones do. Its Enter
  // accepts the text it offers and must not send half a sentence.
  const composing = useRef(false);
  return (
    <View style={styles.composer}>
      <TextInput
        ref={ref}
        autoFocus
        multiline
        maxNumberOfLines={8}
        submitBehavior="submit"
        value={draft}
        onChangeText={(text, change) => {
          composing.current = change.composing !== null;
          onDraft(text);
        }}
        onSubmit={() => {
          if (!composing.current) onSend();
        }}
        placeholder="Message"
        accessibilityLabel="Message"
        style={[styles.field, styles.fill]}
        focusStyle={styles.fieldFocus}
      />
      {replying ? (
        <Button title="Stop" color={PLAIN_BUTTON} onPress={onStop} />
      ) : (
        <Button title="Send" disabled={draft.trim() === ""} onPress={onSend} />
      )}
    </View>
  );
}
