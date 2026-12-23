import { Pressable, ScrollView, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, CARD_FILL, Card, lifted, useStyles } from "../kit.js";

const FOCUS_RING = {
  light: accents.focus,
  dark: lifted(accents.focus),
} as const;
const HOVER_FILL = { light: "#fff0e6", dark: "#4a2c1c" } as const;
const PRESSED_FILL = { light: "#f5c5a6", dark: "#6e3d22" } as const;

export function FocusSection(): ReactNode {
  const styles = useStyles();
  const [focus, setFocus] = useState("none");
  const [blur, setBlur] = useState("none");
  const [lastKey, setLastKey] = useState("key: none");
  const [press, setPress] = useState({ count: 0, source: "none" });
  const target = (label: string) => (
    <Pressable
      key={label}
      style={{
        height: 32,
        flexShrink: 0,
        borderWidth: 2,
        // The card's own fill: the border shows only when focus recolours it.
        borderColor: CARD_FILL,
        padding: 4,
      }}
      focusStyle={{ borderColor: FOCUS_RING }}
      hoverStyle={{ backgroundColor: HOVER_FILL }}
      pressedStyle={{ backgroundColor: PRESSED_FILL }}
      onFocus={() => setFocus(label)}
      onBlur={() => setBlur(label)}
      onPress={() =>
        setPress((previous) => ({ count: previous.count + 1, source: label }))
      }
      onKeyDown={(event) =>
        setLastKey(
          `key_down ${event.key} [${Object.entries(event.modifiers)
            .filter(([, enabled]) => enabled)
            .map(([modifier]) => modifier)
            .join(" ")}]`,
        )
      }
      onKeyUp={(event) =>
        setLastKey(
          `key_up ${event.key} [${Object.entries(event.modifiers)
            .filter(([, enabled]) => enabled)
            .map(([modifier]) => modifier)
            .join(" ")}]`,
        )
      }
    >
      <Text style={styles.listText}>{label}</Text>
    </Pressable>
  );
  return (
    <Card number={12} title="Focus and keyboard" accent={accents.focus}>
      <Text style={styles.caption}>{`focus: ${focus} · blur: ${blur}`}</Text>
      <Text style={styles.caption}>{lastKey}</Text>
      <Text style={styles.caption}>
        {`presses ${press.count} · last: ${press.source}`}
      </Text>
      <View style={{ flexDirection: "row", gap: 4 }}>
        {[1, 2, 3].map((number) => target(`button ${number}`))}
      </View>
      <ScrollView style={{ height: 100 }}>
        {Array.from({ length: 12 }, (_, index) => target(`row ${index + 1}`))}
      </ScrollView>
    </Card>
  );
}
