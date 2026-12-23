import {
  Modal,
  Button as NativeButton,
  Pressable,
  ScrollView,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

const ARTICLE = [
  "Selection is native. Dragging, double-clicking a word and triple-clicking a paragraph all run in Rust, so they keep working while JS is blocked.",
  "Copy writes exactly the selected characters, across nested spans and line breaks. Select All selects the paragraph that owns the selection.",
  "Scroll this view with the wheel and the selection scrolls with its text.",
].join("\n\n");

export function SelectableTextSection(): ReactNode {
  const styles = useStyles();
  const [dialog, setDialog] = useState(false);
  const [maps, setMaps] = useState(0);
  const [rows, setRows] = useState(0);
  return (
    <Card number={25} title="Selectable text" accent={accents.text}>
      <Text style={styles.caption}>
        Drag, double- or triple-click to select. Cmd+C copies; Cmd+A selects the
        whole paragraph.
      </Text>
      <Text selectable style={styles.error}>
        Error E1042: the bundle signature does not match the public key.
      </Text>
      <Text selectable style={styles.listText}>
        {"Ship to "}
        <Text style={styles.link}>Ada Lovelace</Text>
        {"\n12 Marylebone Road, London\n"}
        <Text
          style={styles.hoverLink}
          hoverStyle={styles.hoverLinkHover}
          onPress={() => setMaps((value) => value + 1)}
        >
          Open in Maps
        </Text>
      </Text>
      <ScrollView
        style={{ height: 90, borderWidth: 1, borderColor: accents.text }}
        contentContainerStyle={{ padding: 6 }}
      >
        <Text selectable style={styles.listText}>
          {ARTICLE}
        </Text>
      </ScrollView>
      <Pressable
        style={styles.pressable}
        hoverStyle={styles.pressableHover}
        onPress={() => setRows((value) => value + 1)}
      >
        <Text style={styles.buttonLabel}>
          This row is a Pressable, so its text never selects
        </Text>
      </Pressable>
      <NativeButton title="Open dialog" onPress={() => setDialog(true)} />
      <Text style={styles.caption}>
        {`Map link presses: ${maps} · row presses: ${rows}`}
      </Text>
      {dialog && (
        <Modal
          transparent
          accessibilityLabel="Selectable text dialog"
          onRequestClose={() => setDialog(false)}
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 320,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text selectable>Order 7F3K-22Q9 is confirmed.</Text>
              <NativeButton title="Close" onPress={() => setDialog(false)} />
            </View>
          </View>
        </Modal>
      )}
    </Card>
  );
}
