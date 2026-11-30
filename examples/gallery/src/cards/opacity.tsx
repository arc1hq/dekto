import type { ReactNode } from "react";
import { Text, View } from "tansy";
import { accents, Card, useStacked, useStyles } from "../kit.js";

export function OpacitySection(): ReactNode {
  const styles = useStyles();
  const stacked = useStacked();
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
        {/* Side by side the pill keeps its whole text and the swatches give way;
            stacked at 300 pt even 12 pt swatches leave it too little, so there it
            drops its floor and wraps rather than run past the card. */}
        <View
          style={[
            { opacity: 0.5, padding: 6, backgroundColor: "#ffdeeb" },
            stacked && { minWidth: 0 },
          ]}
        >
          <Text style={{ fontSize: 13, color: "#a61e4d", opacity: 0.6 }}>
            {"view 0.5 × text 0.6 × "}
            <Text style={{ opacity: 0.5, fontWeight: "bold" }}>span 0.5</Text>
          </Text>
        </View>
      </View>
    </Card>
  );
}
