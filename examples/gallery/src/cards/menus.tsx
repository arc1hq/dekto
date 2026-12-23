import { Menu, Modal, Picker, ScrollView, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { pinnedInk } from "../ink.js";
import { accents, Card, lightStyles, MenuTrigger, useStyles } from "../kit.js";

export function MenusSection(): ReactNode {
  const styles = useStyles();
  const [open, setOpen] = useState<string | null>(null);
  const [context, setContext] = useState({ x: 0, y: 0 });
  const [sidebar, setSidebar] = useState(true);
  const [density, setDensity] = useState("Comfortable");
  const [picker, setPicker] = useState<string | number>("blue");
  const [dialog, setDialog] = useState(false);
  const [lastAction, setLastAction] = useState("none");
  const [actions, setActions] = useState(0);
  const action = (label: string) => {
    setLastAction(label);
    setActions((count) => count + 1);
  };
  const close = () => setOpen(null);
  const closeDialog = () => {
    close();
    setDialog(false);
    action("Close menu dialog");
  };
  return (
    <Card number={18} title="Menus" accent={accents.focus}>
      <Text style={styles.caption}>
        Click or focus a trigger and press Enter, Space or Down. Menus close
        after a choice. Tab is ignored inside; arrows wrap; Escape returns
        focus.
      </Text>
      <View style={styles.row}>
        <Menu
          visible={open === "File"}
          anchor={<MenuTrigger label="File" onOpen={() => setOpen("File")} />}
          offset={4}
          onRequestClose={close}
          accessibilityLabel="File menu"
        >
          <Menu.Item title="New" onPress={() => action("New")} />
          <Menu.Item title="Open…" onPress={() => action("Open")} />
          <Menu.Separator />
          <Menu.Item title="Save" onPress={() => action("Save")} />
          <Menu.Item title="Save as…" onPress={() => action("Save as")} />
          <Menu.Item title="Export (unavailable)" disabled />
        </Menu>
        <Menu
          visible={open === "Edit"}
          anchor={<MenuTrigger label="Edit" onOpen={() => setOpen("Edit")} />}
          offset={4}
          onRequestClose={close}
          accessibilityLabel="Edit menu"
        >
          <Menu.Item title="Undo" onPress={() => action("Undo")} />
          <Menu.Item title="Redo" disabled />
          <Menu.Separator />
          <Menu.Item title="Cut" onPress={() => action("Cut")} />
          <Menu.Item title="Copy" onPress={() => action("Copy")} />
          <Menu.Item title="Paste" onPress={() => action("Paste")} />
        </Menu>
        <Menu
          visible={open === "View"}
          anchor={<MenuTrigger label="View" onOpen={() => setOpen("View")} />}
          offset={4}
          onRequestClose={close}
          accessibilityLabel="View menu"
        >
          <Menu.Item
            title="Show sidebar"
            checked={sidebar}
            onPress={() => {
              setSidebar(!sidebar);
              action(`Sidebar ${sidebar ? "off" : "on"}`);
            }}
          />
          <Menu.Separator />
          {["Comfortable", "Compact"].map((value) => (
            <Menu.Item
              key={value}
              title={value}
              role="menuitemradio"
              checked={density === value}
              onPress={() => {
                setDensity(value);
                action(`Density ${value}`);
              }}
            />
          ))}
        </Menu>
      </View>
      <Text
        style={styles.caption}
      >{`Sidebar: ${sidebar ? "on" : "off"} · Density: ${density}`}</Text>
      <View
        accessibilityLabel="Context menu area"
        onContextMenu={({ nativeEvent }) => {
          setContext({ x: nativeEvent.pageX, y: nativeEvent.pageY });
          setOpen("context");
          action("Context area opened");
        }}
        style={{
          height: 100,
          padding: 8,
          backgroundColor: "#edf2ff",
          borderWidth: 1,
          borderColor: "#91a7ff",
        }}
      >
        <Text style={lightStyles.caption}>
          Right-click or Control-click this area, including near its
          right/bottom edge.
        </Text>
        <Text style={pinnedInk}>
          Outer text ·{" "}
          <Text
            accessibilityLabel="Context menu text span"
            style={styles.hoverLink}
            onContextMenu={({ nativeEvent }) => {
              setContext({ x: nativeEvent.pageX, y: nativeEvent.pageY });
              setOpen("context");
              action("Text span opened");
            }}
          >
            context text span
          </Text>{" "}
          · outer text
        </Text>
      </View>
      <Menu
        visible={open === "context"}
        anchor={context}
        onRequestClose={close}
        accessibilityLabel="Pointer context menu"
      >
        <Menu.Item
          title="Inspect target"
          onPress={() => action("Inspect target")}
        />
        <Menu.Item
          title="Copy location"
          onPress={() =>
            action(
              `Copy location ${Math.round(context.x)}, ${Math.round(context.y)}`,
            )
          }
        />
        <Menu.Separator />
        <Menu.Item title="Unavailable action" disabled />
      </Menu>
      <View style={styles.row}>
        <Menu
          visible={open === "long"}
          anchor={
            <MenuTrigger label="64 commands" onOpen={() => setOpen("long")} />
          }
          offset={4}
          onRequestClose={close}
          accessibilityLabel="Long commands menu"
        >
          <ScrollView style={{ height: 240 }}>
            {open === "long" &&
              Array.from({ length: 64 }, (_, index) => {
                const title =
                  index === 0
                    ? "Apricot 01"
                    : index === 62
                      ? "Save"
                      : index === 63
                        ? "Save as"
                        : `Command ${String(index + 1).padStart(2, "0")}`;
                return (
                  <Menu.Item
                    key={title}
                    title={title}
                    onPress={() => action(title)}
                  />
                );
              })}
          </ScrollView>
        </Menu>
        <Picker
          accessibilityLabel="Menu companion colour"
          selectedValue={picker}
          onValueChange={(value) => {
            setPicker(value);
            action(`Colour ${value}`);
          }}
        >
          <Picker.Item label="Blue" value="blue" />
          <Picker.Item label="Green" value="green" />
          <Picker.Item label="Red (unavailable)" value="red" enabled={false} />
        </Picker>
      </View>
      <MenuTrigger
        label="Open menu dialog"
        onOpen={() => {
          setDialog(true);
          action("Open menu dialog");
        }}
      />
      {dialog && (
        <Modal
          transparent
          onRequestClose={closeDialog}
          accessibilityLabel="Menu test dialog"
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 320,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text>Menu inside a dialog</Text>
              <Menu
                visible={open === "dialog"}
                anchor={
                  <MenuTrigger
                    label="Dialog actions"
                    onOpen={() => setOpen("dialog")}
                  />
                }
                onRequestClose={close}
                offset={4}
                accessibilityLabel="Dialog actions menu"
              >
                <Menu.Item
                  title="Apply in dialog"
                  onPress={() => action("Apply in dialog")}
                />
                <Menu.Item
                  title="Keep editing"
                  onPress={() => action("Keep editing")}
                />
              </Menu>
              <Text
                style={styles.caption}
              >{`last action: ${lastAction} · ${actions}`}</Text>
              <MenuTrigger label="Close menu dialog" onOpen={closeDialog} />
            </View>
          </View>
        </Modal>
      )}
      <Text
        style={styles.caption}
      >{`last action: ${lastAction} · ${actions}`}</Text>
    </Card>
  );
}
