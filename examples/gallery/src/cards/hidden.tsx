import { Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Button, Card, useStyles } from "../kit.js";

export function HiddenSection(): ReactNode {
  const styles = useStyles();
  const [boxHidden, setBoxHidden] = useState(false);
  const [spanHidden, setSpanHidden] = useState(false);
  return (
    <Card number={8} title="Hidden toggling" accent={accents.hidden}>
      <View style={styles.row}>
        <Button
          label={boxHidden ? "Show box" : "Hide box"}
          onPress={() => setBoxHidden((value) => !value)}
        />
        <Button
          label={spanHidden ? "Show span" : "Hide span"}
          onPress={() => setSpanHidden((value) => !value)}
        />
      </View>
      <View style={[styles.row, { backgroundColor: "#fff9db", padding: 4 }]}>
        <View style={{ width: 30, height: 30, backgroundColor: "#ffd43b" }} />
        <View
          hidden={boxHidden}
          style={{ width: 30, height: 30, backgroundColor: accents.hidden }}
        />
        <View style={{ width: 30, height: 30, backgroundColor: "#fab005" }} />
      </View>
      <Text style={styles.caption}>
        The middle box takes no space when hidden.
      </Text>
      <Text style={{ fontSize: 13 }}>
        {"Before "}
        <Text
          hidden={spanHidden}
          style={{ color: accents.hidden, fontWeight: "bold" }}
        >
          [hideable span]
        </Text>
        {" after."}
      </Text>
    </Card>
  );
}
