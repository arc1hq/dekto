import { List, SectionList, StyleSheet, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  list: { height: 200, backgroundColor: "controlBackground" },
  song: {
    height: 40,
    paddingHorizontal: 8,
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
  },
  songText: { flex: 1 },
  artist: { fontSize: 12, color: "secondaryLabel" },
  time: { color: "secondaryLabel", fontVariant: ["tabular-nums"] },
  selected: { color: "selectedLabel" },
  header: {
    height: 24,
    paddingHorizontal: 8,
    justifyContent: "center",
    backgroundColor: "windowBackground",
  },
  letter: { fontSize: 11, fontWeight: "semibold", color: "secondaryLabel" },
  contact: { height: 28, paddingHorizontal: 8, justifyContent: "center" },
});

const SONGS = [
  { id: "1", title: "Morning Light", artist: "The Quiet Hours", time: "3:42" },
  { id: "2", title: "Paper Boats", artist: "Ana Lima", time: "4:05" },
  { id: "3", title: "Northbound", artist: "Field Notes", time: "2:58" },
  { id: "4", title: "Slow River", artist: "The Quiet Hours", time: "5:11" },
  { id: "5", title: "City at Night", artist: "Neon Coast", time: "3:27" },
  { id: "6", title: "Halfway Home", artist: "Ana Lima", time: "4:36" },
];

function Playlist(): ReactNode {
  const [selected, setSelected] = useState<readonly string[]>(["2"]);
  return (
    <List
      style={styles.list}
      accessibilityLabel="Playlist"
      data={SONGS}
      keyExtractor={(song) => song.id}
      itemExtent={40}
      selectionMode="multiple"
      selection={selected}
      onSelectionChange={(selection) => setSelected([...selection.keys()])}
      renderItem={({ item }) => (
        <View style={styles.song}>
          <View style={styles.songText}>
            <Text numberOfLines={1} selectedStyle={styles.selected}>
              {item.title}
            </Text>
            <Text style={styles.artist} selectedStyle={styles.selected}>
              {item.artist}
            </Text>
          </View>
          <Text style={styles.time} selectedStyle={styles.selected}>
            {item.time}
          </Text>
        </View>
      )}
    />
  );
}

const CONTACTS = [
  { key: "A", data: ["Aisha Bello", "Alex Moreau", "Anton Weber"] },
  { key: "B", data: ["Bea Santos", "Bruno Costa"] },
  { key: "C", data: ["Camille Durand", "Chen Wei", "Clara Jensen"] },
  { key: "D", data: ["Daniel Okafor", "Dina Haddad"] },
];

function Contacts(): ReactNode {
  return (
    <SectionList
      style={styles.list}
      accessibilityLabel="Contacts"
      sections={CONTACTS}
      keyExtractor={(name) => name}
      itemExtent={28}
      selectionMode="single"
      stickySectionHeadersEnabled
      renderSectionHeader={({ section }) => (
        <View style={styles.header}>
          <Text style={styles.letter}>{section.key}</Text>
        </View>
      )}
      renderItem={({ item }) => (
        <View style={styles.contact}>
          <Text selectedStyle={styles.selected}>{item}</Text>
        </View>
      )}
    />
  );
}

export function Lists(): ReactNode {
  return (
    <Page
      title="Lists"
      summary="A list draws only the rows in view, so it stays fast with thousands. Arrows move the selection; Shift and Command select more."
    >
      <Example title="A playlist that selects several songs">
        <Playlist />
      </Example>
      <Example title="Contacts under their letters">
        <Contacts />
      </Example>
    </Page>
  );
}
