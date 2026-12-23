import {
  Button,
  Menu,
  type MenuPoint,
  Popover,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  row: { flexDirection: "row", alignItems: "center", gap: 12 },
  note: { color: "secondaryLabel" },
  photo: {
    height: 64,
    borderRadius: 8,
    backgroundColor: "fill",
    alignItems: "center",
    justifyContent: "center",
  },
  popover: { width: 240, gap: 12 },
  field: { alignSelf: "stretch" },
  actions: { flexDirection: "row", justifyContent: "flex-end", gap: 8 },
});

const ORDERS = ["Name", "Date Added", "Size"] as const;

function SortMenu(): ReactNode {
  const [open, setOpen] = useState(false);
  const [order, setOrder] = useState<string>("Date Added");
  return (
    <View style={styles.row}>
      <Menu
        visible={open}
        onRequestClose={() => setOpen(false)}
        accessibilityLabel="Sort by"
        anchor={<Button title="Sort By" onPress={() => setOpen(true)} />}
      >
        {ORDERS.map((name) => (
          <Menu.Item
            key={name}
            title={name}
            role="menuitemradio"
            checked={order === name}
            onPress={() => setOrder(name)}
          />
        ))}
        <Menu.Separator />
        <Menu.Item title="Reverse order" disabled />
      </Menu>
      <Text style={styles.note}>Sorted by {order.toLowerCase()}</Text>
    </View>
  );
}

function PhotoWithMenu(): ReactNode {
  const [at, setAt] = useState<MenuPoint | undefined>();
  const [done, setDone] = useState("Right-click the photo");
  return (
    <>
      <View
        style={styles.photo}
        onContextMenu={({ nativeEvent }) =>
          setAt({ x: nativeEvent.pageX, y: nativeEvent.pageY })
        }
      >
        <Text style={styles.note}>{done}</Text>
      </View>
      {at && (
        <Menu visible anchor={at} onRequestClose={() => setAt(undefined)}>
          <Menu.Item title="Copy" onPress={() => setDone("Copied")} />
          <Menu.Item title="Duplicate" onPress={() => setDone("Duplicated")} />
          <Menu.Separator />
          <Menu.Item
            title="Move to Trash"
            onPress={() => setDone("Moved to Trash")}
          />
        </Menu>
      )}
    </>
  );
}

function RenamePopover(): ReactNode {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("Summer trip");
  const [draft, setDraft] = useState(name);
  return (
    <View style={styles.row}>
      <Popover
        visible={open}
        onRequestClose={() => setOpen(false)}
        accessibilityLabel="Rename album"
        anchor={
          <Button
            title="Rename…"
            onPress={() => {
              setDraft(name);
              setOpen(true);
            }}
          />
        }
      >
        <View style={styles.popover}>
          <TextInput
            autoFocus
            style={styles.field}
            accessibilityLabel="Album name"
            value={draft}
            onChangeText={setDraft}
          />
          <View style={styles.actions}>
            <Button title="Cancel" onPress={() => setOpen(false)} />
            <Button
              title="Rename"
              variant="accent"
              disabled={draft.trim() === ""}
              onPress={() => {
                setName(draft.trim());
                setOpen(false);
              }}
            />
          </View>
        </View>
      </Popover>
      <Text style={styles.note}>Album: {name}</Text>
    </View>
  );
}

export function MenusAndPopovers(): ReactNode {
  return (
    <Page
      title="Menus & popovers"
      summary="A menu lists commands and closes after one. A popover holds a little form next to what it changes."
    >
      <Example title="A pull-down menu with a checked choice">
        <SortMenu />
      </Example>
      <Example title="A context menu">
        <PhotoWithMenu />
      </Example>
      <Example title="A popover">
        <RenamePopover />
      </Example>
    </Page>
  );
}
