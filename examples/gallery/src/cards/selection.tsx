import {
  List,
  type ListSelection,
  Pressable,
  type Section,
  SectionList,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { hundredThousandRows } from "../rows.js";
import { blockJs } from "../stall.js";

const mailFolders: readonly Section<string>[] = [
  { key: "Mailboxes", data: ["Inbox", "Sent", "Drafts"] },
  { key: "Saved", data: ["Archive", "Flagged"] },
];

// Registered, so every row shares one normalised style instead of keeping its own.
const rowStyles = StyleSheet.create({
  folder: { height: 28, padding: 4, fontSize: 12 },
  mail: { height: 48, padding: 4, justifyContent: "center" },
  selectedText: { color: "#ffffff" },
});

export function SelectionSection(): ReactNode {
  const styles = useStyles();
  const [folderSelection, setFolderSelection] = useState<
    ListSelection | readonly string[]
  >(["Inbox"]);
  const [folderKey, setFolderKey] = useState<string | null>("Inbox");
  const [mailStatus, setMailStatus] = useState(
    "Selected: 0 · anchor: none · cursor: none",
  );
  const [lastOpened, setLastOpened] = useState("none");
  const [stalls, setStalls] = useState(0);
  return (
    <Card number={34} title="Selection" accent={accents.list}>
      <Text style={styles.caption}>
        Click, Cmd-click or Shift-click mail; try Shift+Down and Cmd+A.
        Double-click to open. Native selection keeps moving while JS is busy;
        the status catches up afterwards.
      </Text>
      <Pressable
        accessibilityLabel="Busy JS 2 s"
        style={[styles.pressable, styles.stall]}
        hoverStyle={styles.stallHover}
        pressedStyle={styles.stallPressed}
        onPress={() => {
          blockJs(2000);
          setStalls((value) => value + 1);
        }}
      >
        <Text style={styles.buttonLabel}>Busy JS 2 s</Text>
      </Pressable>
      <Text style={styles.caption}>{`JS stalls completed: ${stalls}`}</Text>
      <Text
        style={styles.caption}
      >{`Selected folder key: ${folderKey ?? "none"}`}</Text>
      <View style={{ flexDirection: "row", gap: 6 }}>
        <SectionList
          sections={mailFolders}
          itemExtent={28}
          selectionMode="single"
          selection={folderSelection}
          onSelectionChange={(selection) => {
            setFolderSelection(selection);
            setFolderKey(selection.keys().next().value ?? null);
          }}
          keyExtractor={(item) => item}
          style={{ width: 100, height: 240 }}
          renderSectionHeader={({ section }) => (
            <Text style={[styles.caption, { height: 28, padding: 4 }]}>
              {section.key}
            </Text>
          )}
          renderItem={({ item }) => (
            <Text
              style={rowStyles.folder}
              selectedStyle={rowStyles.selectedText}
            >
              {item}
            </Text>
          )}
        />
        <List
          data={hundredThousandRows}
          windowed
          itemExtent={48}
          selectionMode="multiple"
          defaultSelection={["0"]}
          onSelectionChange={(selection) => {
            setMailStatus(
              `Selected: ${selection.size} · anchor: ${selection.anchor ?? "none"} · cursor: ${selection.cursor ?? "none"}`,
            );
          }}
          onRowAction={({ item }) => setLastOpened(`mail ${item + 1}`)}
          keyExtractor={(item) => String(item)}
          style={{ flexGrow: 1, flexBasis: 0, minWidth: 0, height: 240 }}
          renderItem={({ item }) => (
            <View style={rowStyles.mail}>
              <Text
                style={styles.mailRow}
                selectedStyle={rowStyles.selectedText}
              >
                {`Sender ${item % 100} · Update ${item + 1}`}
              </Text>
              <Text
                style={styles.caption}
                selectedStyle={rowStyles.selectedText}
              >{`Subject: Project mail ${item + 1}`}</Text>
            </View>
          )}
        />
      </View>
      <Text style={styles.caption}>100,000 mail rows · windowed</Text>
      <Text style={styles.caption}>{mailStatus}</Text>
      <Text style={styles.caption}>{`Last opened row: ${lastOpened}`}</Text>
    </Card>
  );
}
