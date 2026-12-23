import {
  Alert,
  Button as NativeButton,
  Switch,
  Text,
  TextInput,
  useQuitRequest,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, counted, useStyles } from "../kit.js";

/** The alert's buttons, in order; `AlertResult.index` names one of them. */
const SAVE = 0;
const CANCEL = 1;

/**
 * A letter that is edited while it differs from its last save, and only then asks before the
 * app quits. The switch makes the app take the question and never answer it, so that the way
 * out is Dekto's own alert, on the next quit.
 */
export function UnsavedChangesSection(): ReactNode {
  const styles = useStyles();
  const [saved, setSaved] = useState("Dear reader,");
  const [letter, setLetter] = useState(saved);
  const [silent, setSilent] = useState(false);
  const [questions, setQuestions] = useState(0);
  const edited = letter !== saved;
  useQuitRequest(
    edited
      ? async () => {
          setQuestions((count) => count + 1);
          if (silent) return new Promise<boolean>(() => {});
          const result = await Alert.show(
            "Save changes to the letter?",
            "Your changes are lost if you do not save them.",
            [
              { text: "Save" },
              { text: "Cancel", style: "cancel" },
              { text: "Don’t Save" },
            ],
          );
          if (result.kind !== "button" || result.index === CANCEL) return false;
          if (result.index === SAVE) setSaved(letter);
          return true;
        }
      : null,
  );
  return (
    <Card number={50} title="Unsaved changes" accent={accents.controls}>
      <Text style={styles.caption}>
        Edit the letter, then quit with Cmd+Q, the close button or the Dock: the
        app asks first. Saved, it quits at once.
      </Text>
      <TextInput
        value={letter}
        onChangeText={setLetter}
        accessibilityLabel="Letter"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <View style={styles.row}>
        <NativeButton
          title="Save letter"
          disabled={!edited}
          onPress={() => setSaved(letter)}
        />
        <Text>{edited ? "Edited" : "Saved"}</Text>
      </View>
      <Switch value={silent} onValueChange={setSilent}>
        <Text style={{ fontSize: 13 }}>Never answer the question</Text>
      </Switch>
      <Text>{`Asked ${counted(questions, "time")}`}</Text>
    </Card>
  );
}
