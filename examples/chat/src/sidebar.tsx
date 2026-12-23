import {
  Button,
  List,
  Menu,
  type MenuPoint,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { memo, type ReactNode, useState } from "react";
import type { Chat } from "./state.js";

const styles = StyleSheet.create({
  sidebar: {
    flex: 1,
    padding: 8,
    gap: 8,
    // macOS has no plain colour for a sidebar.
    backgroundColor: { light: "#f3f3f5", dark: "#28282a" },
  },
  list: { flex: 1, minWidth: 0, minHeight: 0 },
  row: { height: 32, paddingHorizontal: 8, justifyContent: "center" },
  title: { fontSize: 13 },
  selectedTitle: { color: "selectedLabel" },
});

interface SidebarProps {
  readonly chats: readonly Chat[];
  readonly selected: string;
  readonly onSelect: (chat: string) => void;
  readonly onRename: (chat: string) => void;
  readonly onDelete: (chat: string) => void;
}

/** The conversations. Enter or a double-click renames one, and a right click offers both commands. */
export const Sidebar = memo(function Sidebar(props: SidebarProps): ReactNode {
  const { chats, selected, onSelect, onRename, onDelete } = props;
  const [menu, setMenu] = useState<
    { readonly chat: string; readonly at: MenuPoint } | undefined
  >();
  return (
    <View style={styles.sidebar}>
      <Button title="New Chat" onPress={() => onSelect("")} />
      <List
        style={styles.list}
        accessibilityLabel="Conversations"
        data={chats}
        keyExtractor={(chat) => chat.id}
        itemExtent={32}
        selectionMode="single"
        allowsEmptySelection={false}
        selection={selected === "" ? [] : [selected]}
        onSelectionChange={(selection) => {
          const [chat] = selection.keys();
          if (chat !== undefined) onSelect(chat);
        }}
        onRowAction={({ item }) => onRename(item.id)}
        renderItem={({ item }) => (
          <View
            style={styles.row}
            onContextMenu={({ nativeEvent: { pageX, pageY } }) =>
              setMenu({ chat: item.id, at: { x: pageX, y: pageY } })
            }
          >
            <Text
              numberOfLines={1}
              style={styles.title}
              selectedStyle={styles.selectedTitle}
            >
              {item.title}
            </Text>
          </View>
        )}
      />
      {menu && (
        <Menu
          visible
          anchor={menu.at}
          onRequestClose={() => setMenu(undefined)}
        >
          <Menu.Item title="Rename…" onPress={() => onRename(menu.chat)} />
          <Menu.Item title="Delete…" onPress={() => onDelete(menu.chat)} />
        </Menu>
      )}
    </View>
  );
});
