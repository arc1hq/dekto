import type { ReactNode } from "react";
import { Text, View } from "tansy";
import { accents, Card, useStyles } from "../kit.js";

export function OpacitySection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={5} title="Opacity stacking" accent={accents.opacity}>
      <View style={[styles.row, { gap: 10 }]}>
        {[1, 0.75, 0.5, 0.25].map((opacity) => (
          <View
            key={opacity}
            style={{
              width: 52,
              height: 52,
              padding: 6,
              opacity,
              backgroundColor: accents.opacity,
            }}
          >
            <View
              style={{ flexGrow: 1, opacity: 0.5, backgroundColor: "#ffffff" }}
            />
          </View>
        ))}
        <View style={{ opacity: 0.5, padding: 6, backgroundColor: "#ffdeeb" }}>
          <Text style={{ fontSize: 13, color: "#a61e4d", opacity: 0.6 }}>
            {"view 0.5 × text 0.6 × "}
            <Text style={{ opacity: 0.5, fontWeight: "bold" }}>span 0.5</Text>
          </Text>
        </View>
      </View>
    </Card>
  );
}
