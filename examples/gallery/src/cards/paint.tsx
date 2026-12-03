import { Text, View } from "dekto";
import type { ReactNode } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function PaintSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={4} title="Backgrounds, borders, radii" accent={accents.paint}>
      <View style={[styles.row, { gap: 10 }]}>
        <View style={{ width: 44, height: 44, backgroundColor: "#e599f7" }} />
        <View
          style={{
            width: 44,
            height: 44,
            borderWidth: 2,
            borderColor: accents.paint,
          }}
        />
        <View
          style={{
            width: 44,
            height: 44,
            borderWidth: 4,
            borderColor: "#862e9c",
            borderRadius: 10,
            backgroundColor: "#f3d9fa",
          }}
        />
        <View
          style={{
            width: 44,
            height: 44,
            borderRadius: 22,
            backgroundColor: "#be4bdb",
          }}
        />
        <View
          style={{
            width: 70,
            height: 24,
            borderRadius: 40,
            backgroundColor: "#da77f2",
          }}
        />
        <View
          style={{
            width: 44,
            height: 44,
            borderWidth: 6,
            borderColor: "#cc5de880",
            backgroundColor: "#7048e840",
          }}
        />
      </View>
      <Text style={styles.caption}>
        filled · 2pt outline · 4pt rounded · circle · pill (radius clamped) ·
        translucent
      </Text>
    </Card>
  );
}
