import {
  ActivityIndicator,
  Button,
  ProgressBar,
  Slider,
  Stepper,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  slider: { flex: 1 },
  end: { fontSize: 12, color: "secondaryLabel" },
  value: { width: 40, fontVariant: ["tabular-nums"] },
  task: { gap: 8 },
  taskHead: { flexDirection: "row", justifyContent: "space-between" },
  note: { fontSize: 12, color: "secondaryLabel" },
  bar: { flex: 1 },
  busy: { flexDirection: "row", alignItems: "center", gap: 8 },
});

function DisplaySettings(): ReactNode {
  const [brightness, setBrightness] = useState(0.7);
  const [size, setSize] = useState(13);
  return (
    <>
      <Row label="Brightness:">
        <Text style={styles.end}>Low</Text>
        <Slider
          style={styles.slider}
          accessibilityLabel="Brightness"
          value={brightness}
          onValueChange={setBrightness}
        />
        <Text style={styles.end}>High</Text>
      </Row>
      <Row label="Text size:">
        <Text style={styles.value}>{size} pt</Text>
        <Stepper
          accessibilityLabel="Text size"
          minimumValue={9}
          maximumValue={24}
          wraps={false}
          value={size}
          onValueChange={setSize}
        />
      </Row>
      <Row label="Night Shift:">
        <Slider
          style={styles.slider}
          accessibilityLabel="Night Shift warmth"
          disabled
          value={0.3}
        />
      </Row>
    </>
  );
}

function Upload(): ReactNode {
  const [stopped, setStopped] = useState(false);
  const sent = 34;
  const total = 52;
  return (
    <View style={styles.task}>
      <View style={styles.taskHead}>
        <Text>Uploading “Holiday photos”</Text>
        <Text style={styles.note}>
          {stopped ? "Stopped" : `${sent} of ${total} photos`}
        </Text>
      </View>
      <View style={styles.busy}>
        <ProgressBar
          style={styles.bar}
          accessibilityLabel="Upload progress"
          value={sent / total}
        />
        <Button
          title={stopped ? "Resume" : "Stop"}
          onPress={() => setStopped(!stopped)}
        />
      </View>
    </View>
  );
}

function Searching(): ReactNode {
  return (
    <View style={styles.busy}>
      <ActivityIndicator size="small" accessibilityLabel="Searching" />
      <Text style={styles.note}>Looking for printers on this network…</Text>
    </View>
  );
}

export function Values(): ReactNode {
  return (
    <Page
      title="Sliders & progress"
      summary="A slider or a stepper sets a value in a range. A progress bar shows how far a task has come, and a spinner that something is under way."
    >
      <Example title="Display settings">
        <DisplaySettings />
      </Example>
      <Example title="Progress you can measure">
        <Upload />
      </Example>
      <Example title="Progress you cannot">
        <Searching />
      </Example>
    </Page>
  );
}
