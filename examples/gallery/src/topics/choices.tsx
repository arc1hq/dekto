import { Picker, SegmentedControl, StyleSheet } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  picker: { width: 180 },
  segments: { width: 240 },
});

function ExportOptions(): ReactNode {
  const [format, setFormat] = useState("png");
  const [size, setSize] = useState("2x");
  return (
    <>
      <Row label="Format:">
        <Picker
          style={styles.picker}
          accessibilityLabel="Format"
          selectedValue={format}
          onValueChange={setFormat}
        >
          <Picker.Item label="PNG" value="png" />
          <Picker.Item label="JPEG" value="jpeg" />
          <Picker.Item label="HEIC" value="heic" />
          <Picker.Item label="TIFF (needs Pro)" value="tiff" enabled={false} />
        </Picker>
      </Row>
      <Row label="Size:">
        <Picker
          style={styles.picker}
          accessibilityLabel="Size"
          selectedValue={size}
          onValueChange={setSize}
        >
          <Picker.Item label="Actual size" value="1x" />
          <Picker.Item label="Twice as large" value="2x" />
          <Picker.Item label="Three times as large" value="3x" />
        </Picker>
      </Row>
      <Row label="Colour profile:">
        <Picker
          style={styles.picker}
          accessibilityLabel="Colour profile"
          enabled={false}
          selectedValue="srgb"
        >
          <Picker.Item label="sRGB" value="srgb" />
        </Picker>
      </Row>
    </>
  );
}

const VIEWS = ["Day", "Week", "Month", "Year"] as const;

function CalendarView(): ReactNode {
  const [view, setView] = useState(1);
  return (
    <Row label="Show:">
      <SegmentedControl
        style={styles.segments}
        accessibilityLabel="Show"
        values={VIEWS}
        selectedIndex={view}
        onChange={(event) => setView(event.nativeEvent.selectedSegmentIndex)}
      />
    </Row>
  );
}

export function Choices(): ReactNode {
  return (
    <Page
      title="Pop-up menus & segments"
      summary="A pop-up menu picks one of many choices and shows the one picked. A segmented control shows a few choices side by side."
    >
      <Example title="Export settings">
        <ExportOptions />
      </Example>
      <Example title="A segmented control">
        <CalendarView />
      </Example>
    </Page>
  );
}
