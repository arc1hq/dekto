import { Button, Sheet, Text, TextInput, View } from "dekto";
import type { ReactNode } from "react";
import { PLAIN_BUTTON, useStyles } from "./theme.js";

interface RenameSheetProps {
  readonly visible: boolean;
  readonly title: string;
  readonly onTitle: (title: string) => void;
  readonly onRename: () => void;
  readonly onClose: () => void;
}

/** Asks for a conversation's name. An alert has no text field, so this is a sheet. */
export function RenameSheet(props: RenameSheetProps): ReactNode {
  const { visible, title, onTitle, onRename, onClose } = props;
  const styles = useStyles();
  return (
    <Sheet
      visible={visible}
      onRequestClose={onClose}
      accessibilityLabel="Rename Conversation"
      style={styles.sheet}
    >
      <Text style={styles.sheetTitle}>Rename Conversation</Text>
      <TextInput
        autoFocus
        value={title}
        onChangeText={onTitle}
        onSubmit={onRename}
        accessibilityLabel="Name"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <View style={styles.buttons}>
        <Button title="Cancel" color={PLAIN_BUTTON} onPress={onClose} />
        <Button
          title="Rename"
          variant="accent"
          disabled={title.trim() === ""}
          onPress={onRename}
        />
      </View>
    </Sheet>
  );
}
