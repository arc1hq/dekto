import { Image, ScrollView, StyleSheet, Text, View } from "@dekto/core";
import type { ReactNode } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  card: { flexDirection: "row", gap: 16, alignItems: "center" },
  photo: { width: 160, height: 100, borderRadius: 8 },
  details: { flex: 1, gap: 4 },
  name: { fontSize: 15, fontWeight: "semibold" },
  note: { color: "secondaryLabel" },
  tags: { flexDirection: "row", flexWrap: "wrap", gap: 4, marginTop: 4 },
  tag: {
    paddingHorizontal: 8,
    paddingVertical: 4,
    borderRadius: 10,
    backgroundColor: "fill",
  },
  tagText: { fontSize: 11 },
  strip: { height: 104 },
  stripContent: { gap: 12 },
  thumb: { width: 120, height: 80, borderRadius: 6 },
  caption: { fontSize: 11, color: "secondaryLabel", marginTop: 4 },
});

const TAGS = ["Landscape", "Evening", "Lake", "Mountains", "Summer"];

function PhotoCard(): ReactNode {
  return (
    <View style={styles.card}>
      <Image
        source={{ bundle: "lake.png" }}
        resizeMode="cover"
        style={styles.photo}
        accessibilityLabel="A lake at dusk"
      />
      <View style={styles.details}>
        <Text style={styles.name}>Lake at dusk</Text>
        <Text style={styles.note}>640 × 400 · PNG · 57 KB</Text>
        <View style={styles.tags}>
          {TAGS.map((tag) => (
            <View key={tag} style={styles.tag}>
              <Text style={styles.tagText}>{tag}</Text>
            </View>
          ))}
        </View>
      </View>
    </View>
  );
}

const DAYS = [
  "Monday",
  "Tuesday",
  "Wednesday",
  "Thursday",
  "Friday",
  "Saturday",
];

function PhotoStrip(): ReactNode {
  return (
    <ScrollView
      horizontal
      style={styles.strip}
      contentContainerStyle={styles.stripContent}
    >
      {DAYS.map((day) => (
        <View key={day}>
          <Image
            source={{ bundle: "lake.png" }}
            resizeMode="cover"
            style={styles.thumb}
            accessibilityLabel={`Photo from ${day}`}
          />
          <Text style={styles.caption}>{day}</Text>
        </View>
      ))}
    </ScrollView>
  );
}

export function Layout(): ReactNode {
  return (
    <Page
      title="Layout & images"
      summary="Views lay out their children in rows and columns with flexbox. An image comes from the app’s assets folder."
    >
      <Example title="A row beside a picture, with tags that wrap">
        <PhotoCard />
      </Example>
      <Example title="A strip that scrolls sideways">
        <PhotoStrip />
      </Example>
    </Page>
  );
}
