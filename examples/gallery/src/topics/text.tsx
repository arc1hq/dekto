import { Linking, StyleSheet, Text, View } from "@dekto/core";
import type { ReactNode } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  article: { gap: 8 },
  title: { fontSize: 22, fontWeight: "bold" },
  meta: { fontSize: 12, color: "secondaryLabel" },
  body: { lineHeight: 20 },
  strong: { fontWeight: "semibold" },
  quiet: { fontStyle: "italic", color: "secondaryLabel" },
  link: { color: "link" },
  linkHover: { textDecorationLine: "underline" },
  files: { gap: 4, width: 280 },
  file: { flexDirection: "row", gap: 8 },
  fileName: { flex: 1, minWidth: 0 },
  size: { color: "secondaryLabel", fontVariant: ["tabular-nums"] },
  receipt: { gap: 4, width: 260 },
  line: { flexDirection: "row", justifyContent: "space-between" },
  amount: { fontVariant: ["tabular-nums"] },
  total: { fontWeight: "bold", fontVariant: ["tabular-nums"] },
  rule: { height: 1, backgroundColor: "separator", marginVertical: 4 },
  code: { fontFamily: "monospace", fontSize: 12, color: "secondaryLabel" },
});

function Note(): ReactNode {
  return (
    <View style={styles.article}>
      <Text accessibilityRole="header" style={styles.title}>
        A weekend in Lisbon
      </Text>
      <Text style={styles.meta}>Saturday, 14 June · 3 photos</Text>
      <Text selectable style={styles.body}>
        We took the <Text style={styles.strong}>28 tram</Text> up to Graça
        before the crowds, then walked down through Alfama.{" "}
        <Text style={styles.quiet}>Pastéis de nata, again.</Text> The route is
        on the{" "}
        <Text
          style={styles.link}
          hoverStyle={styles.linkHover}
          onPress={() => void Linking.openURL("https://www.openstreetmap.org")}
        >
          map
        </Text>
        .
      </Text>
    </View>
  );
}

const FILES = [
  ["Invoice for the garden renovation, final.pdf", "184 KB"],
  ["IMG_2024-06-14_183012.jpeg", "3.2 MB"],
  ["Notes.txt", "2 KB"],
] as const;

function FileNames(): ReactNode {
  return (
    <View style={styles.files}>
      {FILES.map(([name, size]) => (
        <View key={name} style={styles.file}>
          <Text
            numberOfLines={1}
            ellipsizeMode="middle"
            style={styles.fileName}
          >
            {name}
          </Text>
          <Text style={styles.size}>{size}</Text>
        </View>
      ))}
    </View>
  );
}

function Receipt(): ReactNode {
  return (
    <View style={styles.receipt}>
      <View style={styles.line}>
        <Text>Flat white</Text>
        <Text style={styles.amount}>€3.20</Text>
      </View>
      <View style={styles.line}>
        <Text>Almond croissant</Text>
        <Text style={styles.amount}>€11.40</Text>
      </View>
      <View style={styles.rule} />
      <View style={styles.line}>
        <Text style={styles.strong}>Total</Text>
        <Text style={styles.total}>€14.60</Text>
      </View>
      <Text style={styles.code}>Order 7F3K-2291</Text>
    </View>
  );
}

export function TextTopic(): ReactNode {
  return (
    <Page
      title="Text"
      summary="Text uses the system font. Nest it to change part of a sentence, and let people select what they may want to copy."
    >
      <Example title="Sizes, weights and a link">
        <Note />
      </Example>
      <Example title="Long names, shortened in the middle">
        <FileNames />
      </Example>
      <Example title="Figures that line up">
        <Receipt />
      </Example>
    </Page>
  );
}
