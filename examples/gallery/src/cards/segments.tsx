import { type ReactNode, useState } from "react";
import {
  Pressable,
  RadioGroup,
  ScrollView,
  SegmentedControl,
  StyleSheet,
  Text,
  View,
} from "tansy";
import { accents, Card, useStyles } from "../kit.js";

const densitySegments = [
  "Tight",
  "Regular",
  "Roomy",
  { label: "Spacious", enabled: false },
];

const layoutSegments = ["List", "Grid", "Columns"];

function segmentLabel(segment: string | { label: string } | undefined): string {
  if (segment === undefined) return "none";
  return typeof segment === "string" ? segment : segment.label;
}

const zoomTools = ["Zoom out", "Actual size", "Zoom in"] as const;

const segmentStyles = StyleSheet.create({
  // Focus only recolours a border that is always there, so tools never shift.
  tool: {
    paddingHorizontal: 8,
    paddingVertical: 3,
    borderWidth: 2,
    borderColor: "transparent",
    borderRadius: 6,
    backgroundColor: "#f3f0ff",
    cursor: "pointer",
  },
  toolFocus: { borderColor: accents.segments },
  toolLabel: { fontSize: 12, color: "#2b2a26" },
});

export function SegmentsSection(): ReactNode {
  const styles = useStyles();
  const [density, setDensity] = useState(0);
  const [layout, setLayout] = useState(0);
  const [shipping, setShipping] = useState<string | number>("Standard");
  const [alignment, setAlignment] = useState<string | number>("Left");
  // Each press stores a fresh record, so pressing the same tool again re-renders
  // the card, every group included, with equal declarations and sends no batch.
  const [lastTool, setLastTool] = useState({ name: "none" });
  return (
    <Card number={28} title="Segments & radios" accent={accents.segments}>
      <Text style={styles.caption}>
        Tab enters each group once, on its selection. Arrows move focus and
        Space selects; in the Layout control and both radio groups, arrows
        select as they move.
      </Text>
      <SegmentedControl
        accessibilityLabel="Density"
        values={densitySegments}
        selectedIndex={density}
        onValueChange={(_value, index) => setDensity(index)}
      />
      <SegmentedControl
        accessibilityLabel="Layout"
        values={layoutSegments}
        selectionFollowsFocus
        selectedIndex={layout}
        onValueChange={(_value, index) => setLayout(index)}
      />
      <Text style={styles.caption}>
        {`Density: ${segmentLabel(densitySegments[density])} · Layout: ${segmentLabel(layoutSegments[layout])}`}
      </Text>
      <RadioGroup
        accessibilityLabel="Shipping"
        value={shipping}
        onValueChange={setShipping}
      >
        <RadioGroup.Item value="Standard" label="Standard" />
        <RadioGroup.Item value="Express" label="Express" />
        <RadioGroup.Item value="Overnight" label="Overnight" />
      </RadioGroup>
      {/* The four radios need about 284 pt in one row, which cannot wrap: where
          the card is narrower, the row scrolls sideways instead of running past it. */}
      <ScrollView horizontal>
        <RadioGroup
          accessibilityLabel="Alignment"
          orientation="horizontal"
          value={alignment}
          onValueChange={setAlignment}
        >
          <RadioGroup.Item value="Left" label="Left" />
          <RadioGroup.Item value="Center" label="Center" />
          <RadioGroup.Item value="Right" label="Right" />
          <RadioGroup.Item value="Justify" label="Justify" enabled={false} />
        </RadioGroup>
      </ScrollView>
      <Text style={styles.caption}>
        {`Shipping: ${shipping} · Alignment: ${alignment}`}
      </Text>
      <View
        focusGroup={{
          orientation: "horizontal",
          wrap: false,
          activation: "manual",
        }}
        accessibilityRole="toolbar"
        accessibilityLabel="Zoom"
        style={styles.row}
      >
        {zoomTools.map((tool) => (
          <Pressable
            key={tool}
            accessibilityLabel={tool}
            onPress={() => setLastTool({ name: tool })}
            style={segmentStyles.tool}
            focusStyle={segmentStyles.toolFocus}
          >
            <Text style={segmentStyles.toolLabel}>{tool}</Text>
          </Pressable>
        ))}
      </View>
      <Text style={styles.caption}>{`Last tool: ${lastTool.name}`}</Text>
    </Card>
  );
}
