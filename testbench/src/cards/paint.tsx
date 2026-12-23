import { Pressable, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, darkStyles, useStyles } from "../kit.js";

/**
 * Shadow opacities. Black at a quarter reads on the white card, but over the Dark
 * card (40) it would only darken the edge to 30, so Dark roughly doubles each; the
 * demo cards keep their light fills in both appearances.
 */
const LIGHT_DEPTH = { rest: 0.25, lift: 0.35, glow: 0.4 };
const DARK_DEPTH = { rest: 0.55, lift: 0.75, glow: 0.6 };

/** A card at rest: a soft black shadow 2 pt below it. */
function soft(opacity: number) {
  return {
    shadowColor: "#000000",
    shadowOffset: { width: 0, height: 2 },
    shadowOpacity: opacity,
    shadowRadius: 6,
  };
}

/** A lifted card: the shadow falls farther and spreads wider. It names no colour. */
function raised(opacity: number) {
  return {
    shadowOffset: { width: 0, height: 6 },
    shadowOpacity: opacity,
    shadowRadius: 12,
  };
}

const SHADOW_CARD = { width: 56, height: 40, borderRadius: 6 };

export function PaintSection(): ReactNode {
  const styles = useStyles();
  const depth = styles === darkStyles ? DARK_DEPTH : LIGHT_DEPTH;
  const [pinned, setPinned] = useState(false);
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
      <View style={[styles.row, { gap: 10 }]}>
        {/* A separator: only the bottom side has width. */}
        <View
          style={{
            width: 44,
            height: 44,
            borderBottomWidth: 2,
            borderColor: accents.paint,
            backgroundColor: "#f3d9fa",
          }}
        />
        {/* A tab: only the top corners round. */}
        <View
          style={{
            width: 44,
            height: 44,
            borderTopLeftRadius: 14,
            borderTopRightRadius: 14,
            backgroundColor: "#be4bdb",
          }}
        />
        {/* A keycap: each side its own width, every corner rounded. */}
        <View
          style={{
            width: 44,
            height: 44,
            borderTopWidth: 1,
            borderRightWidth: 3,
            borderBottomWidth: 6,
            borderLeftWidth: 3,
            borderRadius: 10,
            borderColor: "#862e9c",
            backgroundColor: "#f3d9fa",
          }}
        />
        <View
          style={{
            width: 70,
            height: 44,
            borderWidth: 2,
            borderStyle: "dashed",
            borderRadius: 8,
            borderColor: accents.paint,
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          <Text style={styles.caption}>drop here</Text>
        </View>
      </View>
      <Text style={styles.caption}>
        bottom only · top corners · sides 1, 3, 6, 3 · dashed
      </Text>
      {/* Room above and below, so the blur does not run into the captions. */}
      <View
        style={[
          styles.row,
          { gap: 20, alignItems: "flex-start", paddingVertical: 6 },
        ]}
      >
        {/* The second card is drawn later and pulled back over the first, so its
            shadow falls on the first card's fill. */}
        <View style={{ flexDirection: "row" }}>
          <View
            style={[
              SHADOW_CARD,
              soft(depth.rest),
              { backgroundColor: "#f3d9fa" },
            ]}
          />
          <View
            style={[
              SHADOW_CARD,
              soft(depth.rest),
              { marginLeft: -24, marginTop: 14, backgroundColor: "#e599f7" },
            ]}
          />
        </View>
        {/* The shadow takes the box's corners. */}
        <View
          style={{
            ...SHADOW_CARD,
            borderRadius: 12,
            backgroundColor: "#f3d9fa",
            shadowColor: accents.paint,
            shadowOffset: { width: 0, height: 3 },
            shadowOpacity: depth.glow,
            shadowRadius: 8,
          }}
        />
        {/* Hover keeps the base's colour and raises the rest; a press keeps the
            card raised until the next press. */}
        <Pressable
          accessibilityLabel="Card that lifts on hover"
          accessibilityState={{ selected: pinned }}
          onPress={() => setPinned((value) => !value)}
          style={[
            SHADOW_CARD,
            soft(depth.rest),
            pinned && raised(depth.lift),
            { backgroundColor: "#da77f2", cursor: "pointer" },
          ]}
          hoverStyle={raised(depth.lift)}
        />
      </View>
      <Text style={styles.caption}>
        overlapping shadows · radius 12, purple shadow · hover to lift, press to
        pin
      </Text>
    </Card>
  );
}
