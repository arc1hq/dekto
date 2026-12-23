import { Text, View } from "@dekto/core";
import type { ReactNode } from "react";
import { accents, Card, Chips, lightStyles, useStyles } from "../kit.js";

const justifications = [
  "flex-start",
  "center",
  "flex-end",
  "space-between",
  "space-around",
  "space-evenly",
] as const;
const alignments = ["flex-start", "center", "flex-end", "stretch"] as const;
/**
 * Eight widths, 516 pt in one line with the track's gaps and padding: two lines in a
 * card at 1280 or 960 pt, one at 700 pt, three at 300 pt.
 */
const wrapChips = [
  { width: 48, ink: "#ffa94d" },
  { width: 72, ink: "#fd7e14" },
  { width: 32, ink: accents.flex },
  { width: 88, ink: "#ffa94d" },
  { width: 56, ink: "#fd7e14" },
  { width: 40, ink: accents.flex },
  { width: 80, ink: "#ffa94d" },
  { width: 64, ink: "#fd7e14" },
] as const;

export function FlexSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card
      number={1}
      title="Direction, justify, align, gap"
      accent={accents.flex}
    >
      {justifications.map((justify) => (
        <View key={justify} style={styles.row}>
          <Text style={[styles.caption, { width: 92 }]}>{justify}</Text>
          <View
            style={[styles.track, { flexGrow: 1, justifyContent: justify }]}
          >
            <Chips colour={accents.flex} />
          </View>
        </View>
      ))}
      <View style={[styles.row, { alignItems: "stretch" }]}>
        {alignments.map((align) => (
          <View
            key={align}
            style={{
              flexGrow: 1,
              height: 64,
              padding: 4,
              gap: 3,
              alignItems: align,
              backgroundColor: "#fff4e6",
              borderRadius: 4,
            }}
          >
            <Text style={lightStyles.caption}>{align}</Text>
            <View
              style={{
                height: 10,
                minWidth: 22,
                backgroundColor: accents.flex,
              }}
            />
          </View>
        ))}
      </View>
      <View
        style={[styles.track, { flexDirection: "column", height: 60, gap: 8 }]}
      >
        <View style={{ height: 8, backgroundColor: "#ffa94d" }} />
        <View style={{ height: 8, backgroundColor: "#fd7e14" }} />
        <View style={{ height: 8, backgroundColor: accents.flex }} />
      </View>
      <Text style={styles.caption}>
        flexWrap: "wrap", gap 4: the chips break onto a new line as the card
        narrows
      </Text>
      <View style={[styles.track, { height: "auto", flexWrap: "wrap" }]}>
        {wrapChips.map(({ width, ink }) => (
          <View
            key={width}
            style={[styles.chip, { width, height: 14, backgroundColor: ink }]}
          />
        ))}
      </View>
      <Text style={styles.caption}>
        alignItems: "flex-start"; the last chip alone takes alignSelf:
        "flex-end"
      </Text>
      <View
        style={[styles.track, { height: "auto", alignItems: "flex-start" }]}
      >
        <View
          style={[styles.chip, { height: 34, backgroundColor: "#ffa94d" }]}
        />
        <Chips colour={accents.flex} count={2} />
        <View
          style={[
            styles.chip,
            { alignSelf: "flex-end", backgroundColor: accents.flex },
          ]}
        />
      </View>
    </Card>
  );
}
