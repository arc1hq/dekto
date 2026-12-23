import {
  Button,
  StyleSheet,
  Text,
  TextInput,
  Toolbar,
  ToolbarItem,
  ToolbarSpacer,
  useColorScheme,
  useIsKeyWindow,
  useWindowDimensions,
  View,
  Window,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  row: { flexDirection: "row", alignItems: "center", gap: 12 },
  note: { color: "secondaryLabel" },
  editor: { flex: 1 },
  text: { flex: 1, margin: 16 },
});

function NoteWindow(props: { readonly onClose: () => void }): ReactNode {
  const [text, setText] = useState("Buy flowers for Saturday.");
  const [pinned, setPinned] = useState(false);
  return (
    <Window
      title="Note"
      width={420}
      height={300}
      minWidth={320}
      minHeight={200}
      edited={text !== "Buy flowers for Saturday."}
      onRequestClose={props.onClose}
    >
      <Toolbar accessibilityLabel="Note toolbar">
        <ToolbarItem label="Clear" onPress={() => setText("")} />
        <ToolbarItem
          label="Pin"
          selected={pinned}
          onPress={() => setPinned(!pinned)}
        />
        <ToolbarSpacer flexible />
        <ToolbarItem label="Share" disabled />
      </Toolbar>
      <View style={styles.editor}>
        <TextInput
          multiline
          style={styles.text}
          accessibilityLabel="Note"
          value={text}
          onChangeText={setText}
        />
      </View>
    </Window>
  );
}

function OpenNote(): ReactNode {
  const [open, setOpen] = useState(false);
  return (
    <View style={styles.row}>
      <Button
        title={open ? "Close Note" : "Open Note"}
        onPress={() => setOpen(!open)}
      />
      <Text style={styles.note}>
        {open ? "The note has a window of its own." : "Opens a second window."}
      </Text>
      {open && <NoteWindow onClose={() => setOpen(false)} />}
    </View>
  );
}

function ThisWindow(): ReactNode {
  const { width, height } = useWindowDimensions();
  const scheme = useColorScheme();
  const key = useIsKeyWindow();
  return (
    <>
      <Row label="Size:">
        <Text>
          {Math.round(width)} × {Math.round(height)} points
        </Text>
      </Row>
      <Row label="Appearance:">
        <Text>{scheme === "dark" ? "Dark" : "Light"}</Text>
      </Row>
      <Row label="In front:">
        <Text>{key ? "Yes, it takes the keys" : "No"}</Text>
      </Row>
    </>
  );
}

export function WindowsAndToolbars(): ReactNode {
  return (
    <Page
      title="Windows & toolbars"
      summary="Render a Window and the app has another window until you stop rendering it. A toolbar goes first in a window and holds its commands."
    >
      <Example title="What a window knows about itself">
        <ThisWindow />
      </Example>
      <Example title="A second window with a toolbar">
        <OpenNote />
      </Example>
    </Page>
  );
}
