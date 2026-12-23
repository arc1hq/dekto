import { Text, View, type ViewStyle } from "@dekto/core";
import type { ReactNode } from "react";
import { accents, Card } from "../kit.js";

export function SizingSection(): ReactNode {
  const bar = (style: ViewStyle, colour: string, label: string) => (
    <View
      style={[
        {
          height: 20,
          justifyContent: "center",
          paddingLeft: 4,
          backgroundColor: colour,
        },
        style,
      ]}
    >
      <Text style={{ fontSize: 10, color: "#ffffff" }}>{label}</Text>
    </View>
  );
  return (
    <Card number={3} title="Grow, shrink, basis" accent={accents.sizing}>
      <View style={{ flexDirection: "row", gap: 4 }}>
        {bar({ flexGrow: 1 }, "#74c0fc", "grow 1")}
        {bar({ flexGrow: 2 }, "#339af0", "grow 2")}
        {bar({ flexGrow: 3 }, accents.sizing, "grow 3")}
      </View>
      <View style={{ flexDirection: "row", gap: 4, width: 220 }}>
        {bar({ width: 140, flexShrink: 0 }, "#1864ab", "shrink 0")}
        {bar({ width: 140, flexShrink: 1 }, "#4dabf7", "shrink 1")}
      </View>
      <View style={{ flexDirection: "row", gap: 4 }}>
        {bar({ flexBasis: 60 }, "#a5d8ff", "basis 60")}
        {bar({ flexBasis: "40%" }, "#1c7ed6", "basis 40%")}
        {bar({ flex: 1 }, "#228be6", "flex 1")}
      </View>
    </Card>
  );
}
