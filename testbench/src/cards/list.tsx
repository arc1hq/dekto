import { ScrollView, StyleSheet, Text, View } from "@dekto/core";
import { type ReactNode, useMemo, useState } from "react";
import { accents, Button, Card, counted, useStyles } from "../kit.js";

// Every row stays mounted (about 8 KB of heap each), so the count is only as large
// as the card needs: far more rows than its viewport while keeping the gallery's
// heap headroom. Cards 13 and 23 show 100,000 windowed rows.
const LIST_ROWS = 1_000;

const listRowBase = {
  flexDirection: "row",
  justifyContent: "space-between",
  gap: 8,
  paddingHorizontal: 6,
  paddingVertical: 2,
} as const;

// Every eager row is retained, so each takes whole registered styles: one shared
// normalised style per kind instead of a merged copy per row (about 1.7 KB a row).
const listStyles = StyleSheet.create({
  evenRow: { ...listRowBase, backgroundColor: "#f8f9fa" },
  oddRow: { ...listRowBase, backgroundColor: "#e9ecef" },
  // A text's automatic minimum width is its unwrapped line, so a label in a row
  // overflows instead of wrapping unless that floor is removed.
  label: { fontSize: 11, color: "#2b2a26", flexShrink: 1, minWidth: 0 },
  number: { fontSize: 11, color: "#868e96", flexShrink: 0 },
});

/** A plain element, not a component: a component would add a fiber to every row. */
function listRow(index: number, label: string): ReactNode {
  return (
    <View
      key={index}
      style={index % 2 === 0 ? listStyles.evenRow : listStyles.oddRow}
    >
      <Text style={listStyles.label}>{label}</Text>
      <Text style={listStyles.number}>{`#${(index * 7919) % 10007}`}</Text>
    </View>
  );
}

// Only row 0 changes, so the other rows are built once. Hiding the list or editing
// row 0 then re-renders the card but stops at this element, instead of re-rendering
// every row and keeping a second fiber for each of its nodes (about 5.7 MB).
const unchangingListRows = (
  <>
    {Array.from({ length: LIST_ROWS - 1 }, (_, offset) =>
      listRow(offset + 1, `Row ${offset + 1}`),
    )}
  </>
);

export function ListSection(): ReactNode {
  const styles = useStyles();
  const [shown, setShown] = useState(true);
  const [edits, setEdits] = useState(0);
  // Row 0 changes only on an edit: an appearance flip re-renders the card for its
  // sheet but builds no row.
  const firstRow = useMemo(
    () =>
      listRow(
        0,
        edits > 0
          ? `Row 0, edited ${counted(edits, "time")}, now long enough to wrap onto another line and push every row below it down`
          : "Row 0",
      ),
    [edits],
  );
  return (
    <Card
      number={9}
      title={`Large list: ${LIST_ROWS} rows`}
      accent={accents.list}
    >
      <View style={styles.row}>
        <Button
          label={shown ? "Hide list" : "Show list"}
          onPress={() => setShown((value) => !value)}
        />
        <Button
          label="Edit row 0"
          onPress={() => setEdits((value) => value + 1)}
        />
      </View>
      <Text style={styles.caption}>
        Scrolls natively; only rows in view are painted. Hiding keeps the scroll
        position.
      </Text>
      <View hidden={!shown}>
        <ScrollView
          style={{ height: 220, borderWidth: 1, borderColor: "#adb5bd" }}
        >
          {firstRow}
          {unchangingListRows}
        </ScrollView>
      </View>
    </Card>
  );
}
