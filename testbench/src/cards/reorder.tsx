import {
  List,
  Button as NativeButton,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

// Registered, so every row shares one normalised style instead of keeping its own.
const rowStyles = StyleSheet.create({
  row: {
    height: 28,
    paddingHorizontal: 6,
    justifyContent: "center",
    borderWidth: 2,
    borderColor: "transparent",
  },
  focus: { borderColor: "#4263eb" },
});

export function ReorderSection(): ReactNode {
  const styles = useStyles();
  const [shortRows, setShortRows] = useState(() =>
    Array.from({ length: 8 }, (_, index) => index),
  );
  const [longRows, setLongRows] = useState(() =>
    Array.from({ length: 10_000 }, (_, index) => index),
  );
  const [status, setStatus] = useState("Last reorder: none");
  const [, rerender] = useState(0);
  const move = (
    rows: readonly number[],
    from: number,
    to: number,
    item: number,
  ) => {
    const next = rows.slice();
    next.splice(from, 1);
    next.splice(to, 0, item);
    return next;
  };
  const row = (item: number, label: string) => (
    <View
      focusable
      accessibilityLabel={`${label} row ${item + 1}`}
      style={rowStyles.row}
      focusStyle={rowStyles.focus}
    >
      <Text style={styles.listText}>{`${label} row ${item + 1}`}</Text>
    </View>
  );
  return (
    <Card number={30} title="Reorder" accent={accents.sections}>
      <Text style={styles.caption}>
        Drag a row to move it, Escape cancels, Option+Up/Down moves the focused
        row. Hold near the edge of the 10,000-row list to auto-scroll.
      </Text>
      <Text style={styles.caption}>{status}</Text>
      <List
        data={shortRows}
        itemExtent={28}
        keyExtractor={String}
        style={{ height: 224 }}
        onReorder={({ from, to, item, input }) => {
          setShortRows((rows) => move(rows, from, to, item));
          setStatus(
            `Last reorder: short {from: ${from}, to: ${to}, input: ${input}}`,
          );
        }}
        renderItem={({ item }) => row(item, "Short")}
      />
      <Text style={styles.caption}>
        10,000 rows · windowed auto-scroll check
      </Text>
      <List
        data={longRows}
        windowed
        initialNumToRender={12}
        itemExtent={28}
        keyExtractor={String}
        style={{ height: 168 }}
        onReorder={({ from, to, item, input }) => {
          setLongRows((rows) => move(rows, from, to, item));
          setStatus(
            `Last reorder: windowed {from: ${from}, to: ${to}, input: ${input}}`,
          );
        }}
        renderItem={({ item }) => row(item, "Windowed")}
      />
      <NativeButton
        title="Re-render reorder"
        onPress={() => rerender((value) => value + 1)}
      />
    </Card>
  );
}
