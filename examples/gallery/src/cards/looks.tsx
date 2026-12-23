import {
  Button as NativeButton,
  StyleSheet,
  type SystemColor,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

/** Every name a colour can have, in the order of the table in docs/host-apis.md. */
const NAMES = [
  "label",
  "secondaryLabel",
  "tertiaryLabel",
  "placeholder",
  "link",
  "separator",
  "windowBackground",
  "controlBackground",
  "textBackground",
  "fill",
  "accent",
  "accentPressed",
  "selection",
  "selectedLabel",
  "destructive",
  "destructivePressed",
  "focusRing",
] as const satisfies readonly SystemColor[];

const looks = StyleSheet.create({
  // Two swatches fit side by side on the narrowest card, 254 pt inside.
  swatch: { width: 122, flexDirection: "row", gap: 6, alignItems: "center" },
  // The line shows the names that are white or the card's own colour.
  color: {
    width: 14,
    height: 14,
    borderRadius: 3,
    borderWidth: 1,
    borderColor: "separator",
  },
  name: { fontSize: 11, color: "secondaryLabel" },
  pair: {
    padding: 6,
    borderRadius: 4,
    fontSize: 12,
    backgroundColor: { light: "#fff4ce", dark: "#4a3d12" },
  },
});

/**
 * The colours macOS names, a pair, and the looks of Button and TextInput with no style of
 * the app's own. Nothing here reads the appearance: native turns all of it.
 * docs/appearance.md is the guide.
 */
export function LooksSection(): ReactNode {
  const styles = useStyles();
  const [pressed, setPressed] = useState("none");
  const [text, setText] = useState("");
  return (
    <Card number={54} title="Colours and looks" accent={accents.controls}>
      <Text style={styles.caption}>
        Change the appearance on card 43, or the accent in System Settings: each
        swatch follows, and no JS runs for it.
      </Text>
      <View style={styles.wrappingRow}>
        {NAMES.map((name) => (
          <View key={name} style={looks.swatch}>
            <View style={[looks.color, { backgroundColor: name }]} />
            <Text style={looks.name}>{name}</Text>
          </View>
        ))}
      </View>
      <Text style={looks.pair}>
        A pair: pale yellow in Light, brown in Dark
      </Text>
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Standard look"
          onPress={() => setPressed("standard")}
        />
        <NativeButton
          title="Accent look"
          variant="accent"
          onPress={() => setPressed("accent")}
        />
        <NativeButton
          title="Borderless look"
          variant="borderless"
          onPress={() => setPressed("borderless")}
        />
        <NativeButton
          title="Destructive look"
          destructive
          onPress={() => setPressed("destructive")}
        />
        <NativeButton
          title="Destructive accent look"
          variant="accent"
          destructive
          onPress={() => setPressed("destructive accent")}
        />
      </View>
      <Text style={styles.caption}>{`Last look pressed: ${pressed}`}</Text>
      <TextInput
        value={text}
        onChangeText={setText}
        placeholder="A field with no style"
        accessibilityLabel="Framed field"
      />
    </Card>
  );
}
