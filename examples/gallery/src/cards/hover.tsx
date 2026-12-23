import { Pressable, ScrollView, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, lightStyles, useStyles } from "../kit.js";
import { blockJs } from "../stall.js";

const HOVER_ROWS = 200;

// The rows hold no state, so they are built once: a press elsewhere in the card
// re-renders the card but bails out at this element instead of re-rendering (and
// keeping a second fiber for) every row.
const hoverRows = (
  <ScrollView
    style={{ height: 140, borderWidth: 1, borderColor: accents.hover }}
  >
    {Array.from({ length: HOVER_ROWS }, (_, index) => (
      <View
        // biome-ignore lint/suspicious/noArrayIndexKey: rows are a fixed numbered sequence.
        key={index}
        style={lightStyles.hoverRow}
        hoverStyle={lightStyles.hoverRowHover}
      >
        <Text style={lightStyles.listText}>{`Hoverable row ${index}`}</Text>
      </View>
    ))}
  </ScrollView>
);

export function HoverSection(): ReactNode {
  const styles = useStyles();
  const [presses, setPresses] = useState(0);
  const [stalls, setStalls] = useState(0);
  const [link, setLink] = useState("none yet");
  return (
    <Card number={11} title="Hover, press, cursor" accent={accents.hover}>
      <Text style={styles.caption}>
        Hover and pressed styles and the cursor are native: they keep working
        while JS is blocked. Block JS, then scroll and hover the list below.
      </Text>
      <View style={styles.row}>
        <Pressable
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
          pressedStyle={styles.pressablePressed}
          onPress={() => setPresses((value) => value + 1)}
        >
          <Text style={styles.buttonLabel}>Pressable</Text>
        </Pressable>
        <Pressable
          style={[styles.pressable, styles.stall]}
          hoverStyle={styles.stallHover}
          pressedStyle={styles.stallPressed}
          onPress={() => {
            blockJs(500);
            setStalls((value) => value + 1);
          }}
        >
          <Text style={styles.buttonLabel}>Block JS for 500 ms</Text>
        </Pressable>
      </View>
      <Text style={styles.caption}>
        {`presses ${presses} · stalls ${stalls} · last link: ${link}`}
      </Text>
      <Text style={{ fontSize: 13 }}>
        {"Links take a hover colour and the pointer: "}
        <Text
          style={styles.hoverLink}
          hoverStyle={styles.hoverLinkHover}
          onPress={() => setLink("first")}
        >
          first link
        </Text>
        {", "}
        <Text
          style={styles.hoverLink}
          hoverStyle={styles.hoverLinkHover}
          onPress={() => setLink("second")}
        >
          second link
        </Text>
        {"; selectable-looking text shows the "}
        <Text style={{ cursor: "text", fontWeight: "medium" }}>I-beam</Text>.
      </Text>
      <View style={styles.grow} hoverStyle={styles.growHover}>
        <Text style={lightStyles.listText}>
          Hover grows this box's vertical padding: a layout overlay.
        </Text>
      </View>
      {hoverRows}
    </Card>
  );
}
