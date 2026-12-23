import {
  Button as NativeButton,
  Switch,
  Text,
  useMenuBar,
  useWindowTitle,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, Chips, useStyles } from "../kit.js";

export function MenuBarSection(): ReactNode {
  const styles = useStyles();
  const [toolbar, setToolbar] = useState(true);
  // As in NSDocument, the document is edited while it has unsaved changes; a
  // further change re-renders without changing any declaration.
  const [changeCount, setChangeCount] = useState(0);
  const [lastCommand, setLastCommand] = useState("none");
  const edited = changeCount > 0;
  useMenuBar({
    menus: [
      {
        label: "File",
        items: [
          {
            label: "New",
            shortcut: "cmd+shift+n",
            onSelect: () => setLastCommand("File › New"),
          },
          { label: "Open…", onSelect: () => setLastCommand("File › Open…") },
          { type: "separator" },
          {
            label: "Revert",
            disabled: true,
            onSelect: () => setLastCommand("File › Revert"),
          },
          {
            label: "Export",
            items: [
              {
                label: "As PDF",
                onSelect: () => setLastCommand("File › Export › As PDF"),
              },
              {
                label: "As PNG",
                onSelect: () => setLastCommand("File › Export › As PNG"),
              },
            ],
          },
        ],
      },
      "edit",
      {
        label: "View",
        items: [
          {
            label: "Show toolbar",
            checked: toolbar,
            onSelect: () => {
              setToolbar((shown) => !shown);
              setLastCommand("View › Show toolbar");
            },
          },
        ],
      },
      "window",
    ],
  });
  useWindowTitle(edited ? "Dekto gallery — Edited" : "Dekto gallery", {
    edited,
  });
  return (
    <Card number={24} title="Menu bar & title" accent={accents.focus}>
      <Text style={styles.caption}>
        This card owns the app menu bar (File, Edit, View, Window) and the
        window title. The View menu checkmark and the Switch share one state.
      </Text>
      <Switch value={toolbar} onValueChange={setToolbar}>
        <Text style={{ fontSize: 13 }}>Show toolbar</Text>
      </Switch>
      <View hidden={!toolbar} style={styles.track}>
        <Chips colour={accents.focus} count={4} />
      </View>
      <View style={styles.row}>
        <NativeButton
          title="Make a change"
          onPress={() => setChangeCount((count) => count + 1)}
        />
        <NativeButton title="Save" onPress={() => setChangeCount(0)} />
      </View>
      <Text>{`Last menu command: ${lastCommand}`}</Text>
    </Card>
  );
}
