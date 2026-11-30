import { type ReactNode, useState } from "react";
import {
  Button as NativeButton,
  OutlineList,
  type OutlineListProps,
  ScrollView,
  Text,
} from "tansy";
import { accents, Card, useStyles } from "../kit.js";

type FileTree = OutlineListProps<string>["items"];

// Keys are paths, so they are globally unique and stable; a trailing slash marks a
// folder, and an empty folder is a leaf.
const file = (path: string): FileTree[number] => ({
  key: path,
  value: path.slice(path.lastIndexOf("/") + 1),
});
const folder = (path: string, children: FileTree): FileTree[number] => ({
  key: path,
  value: `${path.slice(path.lastIndexOf("/") + 1)}/`,
  children,
});
const fileTree: FileTree = [
  folder("src", [
    folder("src/components", [
      file("src/components/Button.tsx"),
      file("src/components/List.tsx"),
      file("src/components/Outline.tsx"),
    ]),
    folder("src/hooks", []),
    file("src/index.ts"),
    folder("src/styles", [
      file("src/styles/theme.ts"),
      file("src/styles/tokens.ts"),
    ]),
  ]),
  folder("docs", [
    file("docs/guide.md"),
    folder("docs/api", [file("docs/api/list.md"), file("docs/api/outline.md")]),
    folder("docs/drafts", []),
  ]),
  folder("assets", [
    folder("assets/icons", [
      file("assets/icons/add.svg"),
      file("assets/icons/remove.svg"),
    ]),
    folder("assets/fonts", []),
  ]),
  folder("tests", [
    folder("tests/unit", [file("tests/unit/outline.test.ts")]),
    file("tests/smoke.test.ts"),
  ]),
  file("package.json"),
];
const fileTreeWithoutTests = fileTree.filter((item) => item.key !== "tests");
const NO_EXPANDED: ReadonlySet<string> = new Set();

/** Keys of every item with children, visited without recursion. */
function branchKeys(items: FileTree): ReadonlySet<string> {
  const keys = new Set<string>();
  const pending = [...items];
  for (let next = pending.pop(); next !== undefined; next = pending.pop()) {
    if (next.children !== undefined && next.children.length > 0) {
      keys.add(next.key);
      pending.push(...next.children);
    }
  }
  return keys;
}

export function OutlineSection(): ReactNode {
  const styles = useStyles();
  const [withTests, setWithTests] = useState(true);
  const [expanded, setExpanded] = useState(NO_EXPANDED);
  const [selected, setSelected] = useState<string | null>(null);
  const items = withTests ? fileTree : fileTreeWithoutTests;
  return (
    <Card number={37} title="Outline" accent={accents.list}>
      <Text style={styles.caption}>
        Right and Left open, close and walk folders; Option adds the subtree.
        Removing tests/ keeps its expanded keys, which are ignored until it
        returns.
      </Text>
      {/* Three buttons that cannot shrink, in a row that cannot wrap: a narrow
          card scrolls them sideways. */}
      <ScrollView horizontal contentContainerStyle={styles.row}>
        <NativeButton
          title="Expand all"
          onPress={() => setExpanded(branchKeys(items))}
        />
        <NativeButton
          title="Collapse all"
          onPress={() => setExpanded(NO_EXPANDED)}
        />
        <NativeButton
          title={withTests ? "Remove tests/" : "Restore tests/"}
          onPress={() => setWithTests(!withTests)}
        />
      </ScrollView>
      <Text style={styles.caption}>
        {`Selected: ${selected ?? "none"} · expanded keys: ${expanded.size}`}
      </Text>
      <OutlineList
        items={items}
        accessibilityLabel="Project files"
        itemExtent={22}
        selectionMode="single"
        expandedKeys={expanded}
        onExpandedKeysChange={setExpanded}
        onSelectionChange={(selection) =>
          setSelected(selection.keys().next().value ?? null)
        }
        style={{ height: 220 }}
        // Native draws the indentation and disclosure triangles in each row's gutter.
        renderItem={({ item }) => (
          <Text style={styles.outlineRow} selectedStyle={{ color: "#ffffff" }}>
            {item}
          </Text>
        )}
      />
    </Card>
  );
}
