import { List, Pressable, StyleSheet, Text } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { hundredThousandRows } from "../rows.js";

// Registered, so every row shares one normalised style instead of keeping its own.
const rowStyles = StyleSheet.create({
  row: { height: 48, paddingHorizontal: 6, justifyContent: "center" },
  hover: { backgroundColor: { light: "#e7f5ff", dark: "#1c3a52" } },
  focus: { borderWidth: 2, borderColor: "#4263eb" },
  title: { fontSize: 13 },
});

export function NativeListSection(): ReactNode {
  const styles = useStyles();
  const [lastPressed, setLastPressed] = useState("none");
  return (
    <Card
      number={13}
      title="List: 100,000 rows (windowed)"
      accent={accents.focus}
    >
      <Text style={styles.caption}>{`Last pressed row: ${lastPressed}`}</Text>
      <List
        data={hundredThousandRows}
        windowed
        itemExtent={48}
        keyExtractor={(item) => String(item)}
        style={{ height: 240 }}
        renderItem={({ item }) => (
          <Pressable
            onPress={() => setLastPressed(String(item + 1))}
            style={rowStyles.row}
            hoverStyle={rowStyles.hover}
            focusStyle={rowStyles.focus}
          >
            <Text style={rowStyles.title}>{`Row ${item + 1}`}</Text>
            <Text style={styles.caption}>Native fixed-extent windowing</Text>
          </Pressable>
        )}
      />
    </Card>
  );
}
