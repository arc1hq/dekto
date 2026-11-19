import type { ReactNode } from "react";
import { ScrollView, Text, View } from "tansy";
import { accents, Card, lightStyles, useStyles } from "../kit.js";

const tiles = [
  "#c3fae8",
  "#96f2d7",
  "#63e6be",
  "#38d9a9",
  "#20c997",
  "#12b886",
  "#0ca678",
  "#099268",
  "#087f5b",
  "#0b7285",
  "#1864ab",
  "#364fc7",
];

export function ScrollSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card
      number={10}
      title="Nested scrolling, clipping"
      accent={accents.scroll}
    >
      <ScrollView
        style={{ height: 170, borderWidth: 1, borderColor: "#96f2d7" }}
        contentContainerStyle={{ padding: 6, gap: 6 }}
      >
        <Text style={styles.caption}>
          Vertical outer view; the strip below scrolls sideways and hands
          vertical motion to the outer view.
        </Text>
        <ScrollView
          horizontal
          style={{ height: 56, backgroundColor: "#f1f3f5", borderRadius: 4 }}
          contentContainerStyle={{ padding: 4, gap: 4 }}
        >
          {tiles.map((colour, index) => (
            <View
              key={colour}
              style={{
                width: 64,
                height: 48,
                borderRadius: 4,
                backgroundColor: colour,
                justifyContent: "center",
                alignItems: "center",
              }}
            >
              <Text style={{ fontSize: 11, color: "#ffffff" }}>
                {`tile ${index + 1}`}
              </Text>
            </View>
          ))}
        </ScrollView>
        {Array.from({ length: 8 }, (_, index) => (
          <View
            // biome-ignore lint/suspicious/noArrayIndexKey: rows are a fixed numbered sequence.
            key={index}
            style={{ padding: 6, backgroundColor: "#e6fcf5", borderRadius: 4 }}
          >
            <Text style={lightStyles.listText}>{`Outer row ${index + 1}`}</Text>
          </View>
        ))}
      </ScrollView>
      <View style={[styles.row, { gap: 12 }]}>
        <View
          style={{
            width: 96,
            height: 64,
            overflow: "hidden",
            borderRadius: 12,
            borderWidth: 2,
            borderColor: accents.scroll,
            backgroundColor: "#e6fcf5",
          }}
        >
          {[0, 1, 2, 3].map((stripe) => (
            <View
              key={stripe}
              style={{
                width: 160,
                height: 24,
                flexShrink: 0,
                marginLeft: -20 + stripe * 12,
                backgroundColor: tiles[stripe * 3] ?? accents.scroll,
              }}
            />
          ))}
        </View>
        <Text style={[styles.caption, { flexShrink: 1, minWidth: 0 }]}>
          overflow: hidden clips the stripes to the padding box. Clipping is
          rectangular: rounded corners do not clip yet.
        </Text>
      </View>
    </Card>
  );
}
