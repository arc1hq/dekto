import { StatusItem, StyleSheet, Switch, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  note: { fontSize: 12, color: "secondaryLabel" },
  shortcut: { flexDirection: "row", gap: 8 },
  keys: { fontFamily: "monospace", color: "secondaryLabel" },
});

function FocusTimer(): ReactNode {
  const [shown, setShown] = useState(false);
  const [running, setRunning] = useState(false);
  return (
    <>
      <Row label="Menu bar icon:">
        <Switch
          value={shown}
          onValueChange={setShown}
          accessibilityLabel="Show the timer in the menu bar"
        />
        <Text style={styles.note}>
          {shown ? "Look at the right of the menu bar." : "Off"}
        </Text>
      </Row>
      {shown && (
        <StatusItem
          icon={{ symbol: running ? "timer" : "moon" }}
          tooltip="Focus timer"
          menu={[
            {
              label: running ? "Stop Focus" : "Start Focus",
              onSelect: () => setRunning(!running),
            },
            { type: "separator" },
            { label: "Hide Icon", onSelect: () => setShown(false) },
          ]}
        />
      )}
    </>
  );
}

function AppMenus(): ReactNode {
  return (
    <View>
      <View style={styles.shortcut}>
        <Text>View › Find Topic</Text>
        <Text style={styles.keys}>⌘F</Text>
      </View>
      <Text style={styles.note}>
        The gallery’s own menus come from one useMenuBar call in its app.tsx.
      </Text>
    </View>
  );
}

export function MenuBar(): ReactNode {
  return (
    <Page
      title="Menu bar"
      summary="An app’s menus are declared once with useMenuBar. A StatusItem adds an icon with a menu to the right of the menu bar."
    >
      <Example title="An icon in the menu bar">
        <FocusTimer />
      </Example>
      <Example title="The app’s menus">
        <AppMenus />
      </Example>
    </Page>
  );
}
