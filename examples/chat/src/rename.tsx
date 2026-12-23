import { Button, Sheet, StyleSheet, Text, TextInput, View } from "@dekto/core";
import type { ReactNode } from "react";

const styles = StyleSheet.create({
  sheet: { width: 400, gap: 12 },
  title: { fontSize: 13, fontWeight: "bold" },
  buttons: { flexDirection: "row", gap: 8, justifyContent: "flex-end" },
});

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
  return (
    <Sheet
      visible={visible}
      onRequestClose={onClose}
      accessibilityLabel="Rename Conversation"
      style={styles.sheet}
    >
      <Text style={styles.title}>Rename Conversation</Text>
      <TextInput
        autoFocus
        value={title}
        onChangeText={onTitle}
        accessibilityLabel="Name"
      />
      <View style={styles.buttons}>
        <Button title="Cancel" onPress={onClose} />
        <Button
          title="Rename"
          isDefault
          disabled={title.trim() === ""}
          onPress={onRename}
        />
      </View>
    </Sheet>
  );
}
