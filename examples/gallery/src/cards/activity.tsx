import { ActivityIndicator, Pressable, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function ActivitySection(): ReactNode {
  const styles = useStyles();
  const [animating, setAnimating] = useState(true);
  return (
    <Card number={15} title="ActivityIndicator" accent={accents.controls}>
      <Text style={styles.caption}>
        Native arcs keep rotating while JS is busy. Stopping keeps their boxes;
        reduce motion freezes the arcs.
      </Text>
      <View style={[styles.row, { alignItems: "center", height: 40 }]}>
        <ActivityIndicator
          animating={animating}
          accessibilityLabel="Loading small"
        />
        <ActivityIndicator
          size="large"
          animating={animating}
          accessibilityLabel="Loading large"
        />
        <ActivityIndicator
          size={28}
          color="#e8590c"
          animating={animating}
          accessibilityLabel="Loading orange"
        />
      </View>
      <Pressable
        style={styles.pressable}
        onPress={() => setAnimating((running) => !running)}
      >
        <Text style={styles.buttonLabel}>
          {animating ? "Stop indicators" : "Start indicators"}
        </Text>
      </Pressable>
    </Card>
  );
}
