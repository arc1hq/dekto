import type { ReactNode } from "react";
import { Text, View } from "tansy";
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
    </Card>
  );
}
