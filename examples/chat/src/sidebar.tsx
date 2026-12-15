import { Button, List, Menu, type MenuPoint, Text, View } from "dekto";
import { memo, type ReactNode, useState } from "react";
import type { Chat } from "./state.js";
import { useStyles } from "./theme.js";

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
  const styles = useStyles();
  const [menu, setMenu] = useState<
    { readonly chat: string; readonly at: MenuPoint } | undefined
  >();
  return (
    <View style={styles.sidebar}>
      <Button title="New Chat" onPress={() => onSelect("")} />
      <List
        style={styles.fill}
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
            style={styles.chatRow}
            onContextMenu={({ nativeEvent: { pageX, pageY } }) =>
              setMenu({ chat: item.id, at: { x: pageX, y: pageY } })
            }
          >
            <Text numberOfLines={1} style={styles.chatTitle}>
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
