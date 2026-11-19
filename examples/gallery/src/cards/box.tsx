import type { ReactNode } from "react";
import { View } from "tansy";
import { accents, Card } from "../kit.js";

export function BoxSection(): ReactNode {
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
    </Card>
  );
}
