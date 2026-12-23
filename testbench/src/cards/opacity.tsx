import { Text, View } from "@dekto/core";
import type { ReactNode } from "react";
import { accents, Card, useStacked, useStyles } from "../kit.js";

/**
 * The last pill, whose text is drawn at 0.3 and 0.15 of its ink: only an ink far from its
 * fill survives that, so Dark has a deep fill under a pale ink.
 */
const PILL_FILL = { light: "#ffdeeb", dark: "#3b0f20" } as const;
const PILL_INK = { light: "#a61e4d", dark: "#ffdeeb" } as const;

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
            { opacity: 0.5, padding: 6, backgroundColor: PILL_FILL },
            stacked && { minWidth: 0 },
          ]}
        >
          <Text style={{ fontSize: 13, color: PILL_INK, opacity: 0.6 }}>
            {"view 0.5 × text 0.6 × "}
            <Text style={{ opacity: 0.5, fontWeight: "bold" }}>span 0.5</Text>
          </Text>
        </View>
      </View>
    </Card>
  );
}
