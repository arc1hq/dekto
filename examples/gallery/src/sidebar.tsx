import {
  SearchField,
  SectionList,
  StyleSheet,
  Text,
  View,
  type ViewHandle,
} from "@dekto/core";
import type { ReactNode, Ref } from "react";
import { type Group, search, type Topic } from "./topics.js";

const styles = StyleSheet.create({
  sidebar: {
    flex: 1,
    paddingTop: 12,
    gap: 8,
    // macOS has no colour name for a sidebar; this is its grey in each appearance.
    backgroundColor: { light: "#f3f3f5", dark: "#28282a" },
  },
  search: { marginHorizontal: 8 },
  list: { flex: 1, minHeight: 0, marginHorizontal: 8 },
  // A heading sits closer to the topics under it than to the group above.
  header: {
    height: 36,
    paddingHorizontal: 8,
    paddingBottom: 4,
    justifyContent: "flex-end",
  },
  heading: { fontSize: 11, fontWeight: "semibold", color: "secondaryLabel" },
  row: { height: 28, paddingHorizontal: 8, justifyContent: "center" },
  title: { fontSize: 13 },
  selected: { color: "selectedLabel" },
  empty: { paddingHorizontal: 16, color: "secondaryLabel" },
});

/** The search field and the topics under their headings. */
export function Sidebar(props: {
  readonly query: string;
  readonly onQuery: (query: string) => void;
  readonly selected: string;
  readonly onSelect: (topic: string) => void;
  readonly searchRef: Ref<ViewHandle>;
}): ReactNode {
  const groups = search(props.query);
  return (
    <View style={styles.sidebar}>
      <SearchField
        ref={props.searchRef}
        style={styles.search}
        placeholder="Search"
        accessibilityLabel="Search topics"
        value={props.query}
        onChangeText={props.onQuery}
      />
      {groups.length === 0 ? (
        <Text style={styles.empty}>No topic matches.</Text>
      ) : (
        <SectionList<Topic>
          style={styles.list}
          accessibilityLabel="Topics"
          sections={groups.map((group: Group) => ({
            key: group.key,
            data: group.topics,
          }))}
          keyExtractor={(topic) => topic.key}
          estimatedItemExtent={28}
          selectionMode="single"
          allowsEmptySelection={false}
          selection={[props.selected]}
          onSelectionChange={(selection) => {
            const [topic] = selection.keys();
            if (topic !== undefined) props.onSelect(topic);
          }}
          renderSectionHeader={({ section }) => (
            <View style={styles.header}>
              <Text style={styles.heading}>
                {groups.find((group) => group.key === section.key)?.title}
              </Text>
            </View>
          )}
          renderItem={({ item }) => (
            <View style={styles.row}>
              <Text
                numberOfLines={1}
                style={styles.title}
                selectedStyle={styles.selected}
              >
                {item.title}
              </Text>
            </View>
          )}
        />
      )}
    </View>
  );
}
