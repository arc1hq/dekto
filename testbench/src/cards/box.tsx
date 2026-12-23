import { Text, View, type ViewStyle } from "@dekto/core";
import type { ReactNode } from "react";
import { accents, Card, useStyles } from "../kit.js";

/** A ratio box: no padding and a short label, so its content never widens it. */
function ratioBox(style: ViewStyle, colour: string, label: string) {
  return (
    <View
      style={[
        {
          justifyContent: "center",
          alignItems: "center",
          backgroundColor: colour,
        },
        style,
      ]}
    >
      <Text style={{ fontSize: 10, color: "#ffffff" }}>{label}</Text>
    </View>
  );
}

export function BoxSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card
      number={2}
      title="Padding, margin, sizes, min/max"
      accent={accents.box}
    >
      <View style={{ flexDirection: "row", gap: 8, alignItems: "flex-start" }}>
        <View style={{ padding: 12, backgroundColor: "#d3f9d8" }}>
          <View
            style={{ width: 24, height: 24, backgroundColor: accents.box }}
          />
        </View>
        <View
          style={{
            paddingTop: 2,
            paddingRight: 16,
            paddingBottom: 8,
            paddingLeft: 4,
            backgroundColor: "#b2f2bb",
          }}
        >
          <View
            style={{ width: 24, height: 24, backgroundColor: accents.box }}
          />
        </View>
        <View style={{ backgroundColor: "#ebfbee", padding: 4 }}>
          <View
            style={{
              marginLeft: -8,
              marginTop: 6,
              width: 30,
              height: 18,
              backgroundColor: "#37b24d",
            }}
          />
        </View>
      </View>
      <View style={{ height: 22, backgroundColor: "#ebfbee" }}>
        <View
          style={{ width: "50%", height: "100%", backgroundColor: "#69db7c" }}
        />
      </View>
      <View style={{ flexDirection: "row", gap: 4, height: 22 }}>
        <View
          style={{ width: 300, maxWidth: "30%", backgroundColor: "#8ce99a" }}
        />
        <View style={{ width: 4, minWidth: 60, backgroundColor: "#51cf66" }} />
        <View
          style={{
            minHeight: 30,
            maxHeight: 14,
            width: 40,
            backgroundColor: "#2b8a3e",
          }}
        />
      </View>
      <Text style={styles.caption}>
        aspectRatio: 16 / 9 at half the card's width: the height follows the
        width
      </Text>
      {ratioBox({ width: "50%", aspectRatio: 16 / 9 }, "#40c057", "16 : 9")}
      <Text style={styles.caption}>
        aspectRatio: 1 and 3 / 4 in a 48 pt row: the width follows the height
      </Text>
      <View style={{ flexDirection: "row", gap: 8, height: 48 }}>
        {ratioBox({ aspectRatio: 1 }, "#37b24d", "1 : 1")}
        {ratioBox({ aspectRatio: 3 / 4 }, accents.box, "3 : 4")}
      </View>
      <Text style={styles.caption}>
        marginLeft: "auto" pushes the last box to the row's end
      </Text>
      <View
        style={{ flexDirection: "row", gap: 4, backgroundColor: "#ebfbee" }}
      >
        <View style={{ width: 24, height: 18, backgroundColor: "#8ce99a" }} />
        <View style={{ width: 24, height: 18, backgroundColor: "#51cf66" }} />
        <View
          style={{
            width: 24,
            height: 18,
            marginLeft: "auto",
            backgroundColor: accents.box,
          }}
        />
      </View>
      <Text style={styles.caption}>
        marginHorizontal: "auto" centres an 80 pt box
      </Text>
      <View style={{ backgroundColor: "#ebfbee" }}>
        <View
          style={{
            width: 80,
            height: 18,
            marginHorizontal: "auto",
            backgroundColor: "#40c057",
          }}
        />
      </View>
      <Text style={styles.caption}>
        marginLeft: "auto" in a column: own width, not stretched
      </Text>
      <View style={{ backgroundColor: "#ebfbee" }}>
        <View
          style={{
            height: 18,
            paddingHorizontal: 6,
            justifyContent: "center",
            marginLeft: "auto",
            backgroundColor: accents.box,
          }}
        >
          <Text style={{ fontSize: 10, color: "#ffffff" }}>own width</Text>
        </View>
      </View>
    </Card>
  );
}
