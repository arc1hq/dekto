import { Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import {
  accents,
  Button,
  Card,
  darkStyles,
  lifted,
  useStyles,
} from "../kit.js";

export function PressSection(): ReactNode {
  const styles = useStyles();
  const violet = styles === darkStyles ? lifted("#5f3dc4") : "#5f3dc4";
  const pink = styles === darkStyles ? lifted("#c2255c") : "#c2255c";
  const [pressed, setPressed] = useState("nothing yet");
  const [count, setCount] = useState(0);
  const press = (target: string) => () => {
    setPressed(target);
    setCount((value) => value + 1);
  };
  return (
    <Card number={7} title="Press targets" accent={accents.press}>
      <View style={styles.row}>
        <Button label="View button" onPress={press("view button")} />
        <View
          style={{ padding: 6, backgroundColor: "#e5dbff", borderRadius: 6 }}
          onPress={press("outer view")}
        >
          <View
            style={{ padding: 4, backgroundColor: "#b197fc", borderRadius: 4 }}
            onPress={press("inner view")}
          >
            <Text style={{ fontSize: 11, color: "#ffffff" }}>inner wins</Text>
          </View>
        </View>
      </View>
      <Text style={{ fontSize: 13 }} onPress={press("paragraph")}>
        {"Paragraph with "}
        <Text
          style={{ color: violet, fontWeight: "bold" }}
          onPress={press("first link")}
        >
          first link
        </Text>
        {" and "}
        <Text
          style={{ color: pink, fontWeight: "bold" }}
          onPress={press("second link")}
        >
          second link
        </Text>
        {"; elsewhere the paragraph itself."}
      </Text>
      <Text style={{ fontSize: 13, textAlign: "center" }}>
        {"Centred: "}
        <Text
          style={[styles.link, { color: violet }]}
          onPress={press("centred link")}
        >
          centred link
        </Text>
        {" and "}
        <Text
          style={[styles.link, { color: pink }]}
          onPress={press("centred second")}
        >
          another
        </Text>
      </Text>
      <Text style={{ fontSize: 13, textAlign: "end" }}>
        {"End-aligned: "}
        <Text
          style={[styles.link, { color: violet }]}
          onPress={press("end link")}
        >
          end link
        </Text>
      </Text>
      <Text style={styles.caption}>{`last press: ${pressed} (${count})`}</Text>
    </Card>
  );
}
