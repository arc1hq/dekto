import {
  List,
  Modal,
  Button as NativeButton,
  Pressable,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

const toolbarTools = [
  { glyph: "B", name: "Bold", tooltip: "Bold (⌘B)" },
  { glyph: "I", name: "Italic", tooltip: "Italic (⌘I)" },
  { glyph: "U", name: "Underline", tooltip: "Underline (⌘U)" },
  { glyph: "S", name: "Strikethrough", tooltip: "Strikethrough (⇧⌘X)" },
  { glyph: "¶", name: "Paragraph marks", tooltip: "Show paragraph marks" },
] as const;

const longTooltip =
  "Tooltips wrap at 300 points, so a long explanation becomes a tidy block instead of one line that runs off the window.\n" +
  "Explicit line breaks start a new line.\n\n" +
  "A blank line works too. Press, scroll or type to hide the tooltip; it stays hidden until the pointer moves to another control.";

const TOOLTIP_ROWS = 20;
const tooltipRows = Array.from({ length: TOOLTIP_ROWS }, (_, index) => index);

const tooltipStyles = StyleSheet.create({
  tool: {
    width: 28,
    height: 28,
    alignItems: "center",
    justifyContent: "center",
    borderRadius: 6,
    backgroundColor: "#f1f3f5",
    cursor: "pointer",
  },
  toolHover: { backgroundColor: "#dee2e6" },
  toolGlyph: { fontSize: 13, fontWeight: "bold", color: "#343a40" },
  edgeRow: { flexDirection: "row", justifyContent: "flex-end" },
  listRow: { height: 24, paddingHorizontal: 6, justifyContent: "center" },
});

export function TooltipsSection(): ReactNode {
  const styles = useStyles();
  // Each press stores a fresh record, so pressing the same tool again re-renders
  // the card with equal declarations and sends no batch.
  const [lastTool, setLastTool] = useState({ name: "none" });
  const [dialog, setDialog] = useState(false);
  return (
    <Card number={26} title="Tooltips" accent={accents.press}>
      <Text style={styles.caption}>
        Rest the pointer on a tool for half a second, then slide along the
        toolbar: neighbours switch at once while a tooltip is shown.
      </Text>
      <View style={styles.row}>
        {toolbarTools.map((tool) => (
          <Pressable
            key={tool.name}
            accessibilityLabel={tool.name}
            tooltip={tool.tooltip}
            onPress={() => setLastTool({ name: tool.name })}
            style={tooltipStyles.tool}
            hoverStyle={tooltipStyles.toolHover}
          >
            <Text style={tooltipStyles.toolGlyph}>{tool.glyph}</Text>
          </Pressable>
        ))}
      </View>
      <Text>{`Last tool: ${lastTool.name}`}</Text>
      <View style={styles.row}>
        <Pressable
          accessibilityLabel="Long tooltip"
          tooltip={longTooltip}
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
        >
          <Text style={styles.buttonLabel}>Long tooltip</Text>
        </Pressable>
      </View>
      <Text tooltip="Plain text can carry a tooltip too.">
        Hover this sentence for a tooltip on Text.
      </Text>
      <List
        data={tooltipRows}
        itemExtent={24}
        keyExtractor={(item) => String(item)}
        style={{ height: 120, borderWidth: 1, borderColor: accents.press }}
        renderItem={({ item }) => (
          <View
            tooltip={`Row ${item + 1} of ${TOOLTIP_ROWS}`}
            style={tooltipStyles.listRow}
          >
            <Text style={styles.listText}>{`Row ${item + 1}`}</Text>
          </View>
        )}
      />
      <NativeButton
        title="Open tooltip dialog"
        onPress={() => setDialog(true)}
      />
      {dialog && (
        <Modal
          transparent
          accessibilityLabel="Tooltip dialog"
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
                  width: 280,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text>Tooltips inside a dialog</Text>
              <View style={styles.row}>
                <Pressable
                  accessibilityLabel="Keep"
                  tooltip="Keeps the dialog open"
                  style={styles.pressable}
                  hoverStyle={styles.pressableHover}
                >
                  <Text style={styles.buttonLabel}>Keep</Text>
                </Pressable>
                <Pressable
                  accessibilityLabel="Close tooltip dialog"
                  tooltip="Closes this dialog"
                  onPress={() => setDialog(false)}
                  style={styles.pressable}
                  hoverStyle={styles.pressableHover}
                >
                  <Text style={styles.buttonLabel}>Close</Text>
                </Pressable>
              </View>
            </View>
          </View>
        </Modal>
      )}
      <Text style={styles.caption}>
        Near a window edge a tooltip flips above the pointer or slides back
        inside. Try the button on the right, or scroll this card to the window
        bottom.
      </Text>
      <View style={tooltipStyles.edgeRow}>
        <Pressable
          accessibilityLabel="Edge"
          tooltip="This tooltip stays inside the window near its right edge."
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
        >
          <Text style={styles.buttonLabel}>Edge</Text>
        </Pressable>
      </View>
    </Card>
  );
}
