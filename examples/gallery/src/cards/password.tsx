import { Button as NativeButton, Text, TextInput, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, counted, useStyles } from "../kit.js";

/** A field that hides a key, beside the button that shows it. */
export function PasswordSection(): ReactNode {
  const styles = useStyles();
  const [key, setKey] = useState("");
  const [shown, setShown] = useState(false);
  return (
    <Card number={51} title="Password field" accent={accents.controls}>
      <Text style={styles.caption}>
        Type or paste. The app hears the real text; Copy and Cut do nothing
        while it is hidden. Show and Hide keep the text, caret and undo history.
      </Text>
      <View style={styles.row}>
        <TextInput
          value={key}
          onChangeText={setKey}
          secureTextEntry={!shown}
          placeholder="sk-…"
          accessibilityLabel="API key"
          style={[styles.field, { flex: 1, minWidth: 0 }]}
          focusStyle={styles.fieldFocus}
        />
        <NativeButton
          title={shown ? "Hide" : "Show"}
          accessibilityLabel={shown ? "Hide API key" : "Show API key"}
          onPress={() => setShown(!shown)}
        />
      </View>
      <Text>{`The app has ${counted(key.length, "character")}`}</Text>
    </Card>
  );
}
