import { Button as NativeButton, Text } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function ButtonSection(): ReactNode {
  const styles = useStyles();
  const [presses, setPresses] = useState(0);
  return (
    <Card number={22} title="Button" accent={accents.controls}>
      <Text style={styles.caption}>
        Tab to focus; Enter or Space activates. Hover and press stay native.
      </Text>
      <NativeButton
        title="Press button"
        onPress={() => setPresses(presses + 1)}
        tooltip="Try pointer or keyboard activation"
        accessibilityHint="Increments the count"
      />
      <NativeButton
        title="Custom accent"
        color="#7057c8"
        onPress={() => setPresses(presses + 1)}
      />
      <NativeButton
        title="Disabled button"
        disabled
        onPress={() => setPresses(presses + 1)}
      />
      <Text>{`Button presses: ${presses}`}</Text>
    </Card>
  );
}
