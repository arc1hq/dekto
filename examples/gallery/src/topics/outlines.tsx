import { OutlineList, StyleSheet, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  outline: { height: 240, backgroundColor: "controlBackground" },
  row: { flexDirection: "row", alignItems: "center", gap: 8, flex: 1 },
  name: { flex: 1 },
  count: { fontSize: 12, color: "secondaryLabel", paddingRight: 8 },
  selected: { color: "selectedLabel" },
});

interface Entry {
  readonly key: string;
  readonly value: string;
  readonly children?: readonly Entry[];
}

const file = (folder: string, name: string): Entry => ({
  key: `${folder}/${name}`,
  value: name,
});

const PROJECT: readonly Entry[] = [
  {
    key: "design",
    value: "Design",
    children: [
      file("design", "Logo.sketch"),
      file("design", "Colours.pdf"),
      {
        key: "design/screens",
        value: "Screens",
        children: [
          file("design/screens", "Home.png"),
          file("design/screens", "Settings.png"),
        ],
      },
    ],
  },
  {
    key: "notes",
    value: "Meeting notes",
    children: [file("notes", "Kick-off.md"), file("notes", "Review.md")],
  },
  file("", "Budget.numbers"),
  file("", "Read me.txt"),
];

/** How many items each folder of `entries` holds, by key. */
function counts(entries: readonly Entry[]): Map<string, number> {
  const found = new Map<string, number>();
  for (const entry of entries)
    if (entry.children) {
      found.set(entry.key, entry.children.length);
      for (const [key, count] of counts(entry.children)) found.set(key, count);
    }
  return found;
}

const COUNTS = counts(PROJECT);

function ProjectFiles(): ReactNode {
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(
    new Set(["design"]),
  );
  return (
    <OutlineList
      style={styles.outline}
      accessibilityLabel="Project files"
      items={PROJECT}
      itemExtent={24}
      selectionMode="single"
      expandedKeys={expanded}
      onExpandedKeysChange={setExpanded}
      renderItem={({ item, key }) => (
        <View style={styles.row}>
          <Text style={styles.name} selectedStyle={styles.selected}>
            {item}
          </Text>
          {COUNTS.has(key) && (
            <Text style={styles.count} selectedStyle={styles.selected}>
              {COUNTS.get(key)} items
            </Text>
          )}
        </View>
      )}
    />
  );
}

export function Outlines(): ReactNode {
  return (
    <Page
      title="Outlines"
      summary="An outline shows items inside items, as folders hold files. Right and Left arrows open and close a row; Option opens everything under it."
    >
      <Example title="The files of a project">
        <ProjectFiles />
      </Example>
    </Page>
  );
}
