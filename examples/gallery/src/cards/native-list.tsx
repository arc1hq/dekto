import { List, Pressable, Text } from "dekto";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { hundredThousandRows } from "../rows.js";

export function NativeListSection(): ReactNode {
  const styles = useStyles();
  const [lastPressed, setLastPressed] = useState("none");
  return (
    <Card
      number={13}
      title="List: 100,000 rows (windowed)"
      accent={accents.focus}
    >
      <Text style={styles.caption}>{`Last pressed row: ${lastPressed}`}</Text>
      <List
        data={hundredThousandRows}
        windowed
        itemExtent={48}
        keyExtractor={(item) => String(item)}
        style={{ height: 240 }}
        renderItem={({ item }) => (
          <Pressable
            onPress={() => setLastPressed(String(item + 1))}
            style={{
              height: 48,
              paddingHorizontal: 6,
              justifyContent: "center",
            }}
            hoverStyle={{ backgroundColor: "#e7f5ff" }}
            focusStyle={{ borderWidth: 2, borderColor: "#4263eb" }}
          >
            <Text style={{ fontSize: 13 }}>{`Row ${item + 1}`}</Text>
            <Text style={styles.caption}>Native fixed-extent windowing</Text>
          </Pressable>
        )}
      />
    </Card>
  );
}
