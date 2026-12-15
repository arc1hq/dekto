import {
  Checkbox,
  Modal,
  Button as NativeButton,
  Picker,
  Popover,
  Sheet,
  Text,
  TextInput,
  Toolbar,
  useIsKeyWindow,
  useWindowDimensions,
  View,
  Window,
} from "dekto";
import { Component, type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

/** The document text sizes Settings offers, in points by label. */
const TEXT_SIZES = { Small: 12, Medium: 14, Large: 17 } as const;
type TextSize = keyof typeof TEXT_SIZES;

function isTextSize(value: string | number): value is TextSize {
  return typeof value === "string" && Object.hasOwn(TEXT_SIZES, value);
}

// Module-level items keep the Picker's children stable across renders.
const textSizeChoices = Object.keys(TEXT_SIZES).map((label) => (
  <Picker.Item key={label} label={label} value={label} />
));

/** What Settings changes; every open window reads the one copy. */
interface Preferences {
  readonly textSize: TextSize;
  readonly askBeforeDiscard: boolean;
}

/** Whether the calling component's window is the key one. */
function KeyFact(): ReactNode {
  const styles = useStyles();
  return (
    <Text style={styles.caption}>
      {useIsKeyWindow() ? "Key window" : "Not key"}
    </Text>
  );
}

/**
 * The calling component's window as its hooks see it: whether it is key, and its own
 * content size and scale. Only the windows show it: the card leaves out the size, so
 * resizing the main window commits nothing for it.
 */
function WindowFacts(): ReactNode {
  const styles = useStyles();
  const { width, height, scale } = useWindowDimensions();
  return (
    <View style={styles.row}>
      <KeyFact />
      <Text style={styles.caption}>
        {`${Math.round(width)} × ${Math.round(height)} pt · @${scale}x`}
      </Text>
    </View>
  );
}

/**
 * Renders nothing in place of a window that threw at render, as `<Window>` does when the
 * app already has the most windows open, and hands the message to the card.
 */
class Refusal extends Component<
  { onRefused: (message: string) => void; children: ReactNode },
  { refused: boolean }
> {
  override state = { refused: false };

  static getDerivedStateFromError(): { refused: boolean } {
    return { refused: true };
  }

  override componentDidCatch(error: unknown): void {
    this.props.onRefused(
      error instanceof Error ? error.message : String(error),
    );
  }

  override render(): ReactNode {
    return this.state.refused ? null : this.props.children;
  }
}

/**
 * Settings: a fixed-size window whose content runs under a transparent titlebar, with
 * the window controls in its toolbar. Its close button asks, and the card closes it.
 */
function SettingsWindow(props: {
  preferences: Preferences;
  onChange: (preferences: Preferences) => void;
  onClose: () => void;
}): ReactNode {
  const styles = useStyles();
  const { preferences, onChange } = props;
  return (
    <Window
      title="Settings"
      width={420}
      height={260}
      resizable={false}
      titlebar={{ transparent: true }}
      onRequestClose={props.onClose}
    >
      <Toolbar accessibilityLabel="Settings toolbar">
        <Text style={{ fontSize: 15, fontWeight: "bold" }}>Settings</Text>
      </Toolbar>
      <View style={styles.page}>
        <WindowFacts />
        <View style={styles.row}>
          <Text style={{ fontSize: 13 }}>Document text size</Text>
          <Picker
            accessibilityLabel="Document text size"
            selectedValue={preferences.textSize}
            onValueChange={(value) => {
              if (isTextSize(value))
                onChange({ ...preferences, textSize: value });
            }}
          >
            {textSizeChoices}
          </Picker>
        </View>
        <Checkbox
          value={preferences.askBeforeDiscard}
          onValueChange={(askBeforeDiscard) =>
            onChange({ ...preferences, askBeforeDiscard })
          }
        >
          <Text style={{ fontSize: 13 }}>
            Ask before closing an edited document
          </Text>
        </Checkbox>
        <Text style={styles.caption}>
          Not resizable. The traffic lights sit in the toolbar; drag its empty
          space to move the window.
        </Text>
      </View>
    </Window>
  );
}

/** A Modal over the document's window that asks before its edits are thrown away. */
function DiscardDialog(props: {
  name: string;
  onKeep: () => void;
  onDiscard: () => void;
}): ReactNode {
  const styles = useStyles();
  return (
    <Modal
      transparent
      accessibilityLabel={`Discard changes to ${props.name}?`}
      onRequestClose={props.onKeep}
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
            { width: 300, padding: 20, gap: 12, borderRadius: 8 },
            styles.dialog,
          ]}
        >
          <Text>{`Discard changes to ${props.name}?`}</Text>
          <View style={[styles.row, { justifyContent: "flex-end" }]}>
            <NativeButton
              title="Keep editing"
              color="#868e96"
              onPress={props.onKeep}
            />
            <NativeButton title="Discard" onPress={props.onDiscard} />
          </View>
        </View>
      </View>
    </Modal>
  );
}

/**
 * One document: a resizable window with a minimum size whose close button shows the
 * edited dot while the text differs from what was saved. Asked to close while edited,
 * it stays open and asks in a Modal inside it. Its Popover and Sheet open over it.
 */
function DocumentWindow(props: {
  name: string;
  preferences: Preferences;
  onClose: (how: string) => void;
  onNew: () => void;
}): ReactNode {
  const styles = useStyles();
  const [saved, setSaved] = useState("");
  const [text, setText] = useState("");
  const [asking, setAsking] = useState(false);
  const [info, setInfo] = useState(false);
  const [note, setNote] = useState(false);
  const edited = text !== saved;
  const requestClose = () => {
    if (edited && props.preferences.askBeforeDiscard) setAsking(true);
    else props.onClose(edited ? "discarded unasked" : "closed");
  };
  return (
    <Window
      title={props.name}
      edited={edited}
      width={520}
      height={360}
      minWidth={360}
      minHeight={240}
      onRequestClose={requestClose}
    >
      <View style={styles.page}>
        <WindowFacts />
        <TextInput
          value={text}
          onChangeText={setText}
          accessibilityLabel={`${props.name} text`}
          placeholder="Type to mark the document edited"
          style={[
            styles.field,
            { fontSize: TEXT_SIZES[props.preferences.textSize] },
          ]}
          focusStyle={styles.fieldFocus}
        />
        <View style={styles.wrappingRow}>
          <NativeButton
            title="Save"
            disabled={!edited}
            onPress={() => setSaved(text)}
          />
          <NativeButton title="Close" onPress={requestClose} />
          <Popover
            visible={info}
            anchor={<NativeButton title="Info" onPress={() => setInfo(true)} />}
            offset={4}
            onRequestClose={() => setInfo(false)}
            accessibilityLabel={`${props.name} info`}
            style={{ width: 200, gap: 6 }}
          >
            <Text>{`${text.length} characters`}</Text>
          </Popover>
          <NativeButton title="Note…" onPress={() => setNote(true)} />
          {/* Pressed here, this window is key, so the new one cascades from it. */}
          <NativeButton title="New document" onPress={props.onNew} />
        </View>
        <Text style={styles.caption}>
          {edited
            ? "Edited: the close button, Cmd-W and Close ask first."
            : "Saved."}
        </Text>
      </View>
      <Sheet
        visible={note}
        accessibilityLabel={`${props.name} note`}
        onRequestClose={() => setNote(false)}
        style={{ width: 280, gap: 10 }}
      >
        <Text>{`A sheet on ${props.name}'s window.`}</Text>
        <NativeButton
          title="Done"
          variant="accent"
          onPress={() => setNote(false)}
        />
      </Sheet>
      {asking && (
        <DiscardDialog
          name={props.name}
          onKeep={() => setAsking(false)}
          onDiscard={() => props.onClose("discarded")}
        />
      )}
    </Window>
  );
}

/**
 * A window with no onRequestClose: its close button is disabled and Cmd-W does nothing
 * in it; only its Finish button closes it.
 */
function ExportWindow(props: { onFinish: () => void }): ReactNode {
  const styles = useStyles();
  return (
    <Window title="Export" width={360} height={180} resizable={false}>
      <View style={styles.page}>
        <WindowFacts />
        <Text style={{ fontSize: 13 }}>
          Exporting. This window cannot be closed by hand.
        </Text>
        <NativeButton title="Finish" onPress={props.onFinish} />
      </View>
    </Window>
  );
}

export function WindowsSection(): ReactNode {
  const styles = useStyles();
  const [preferences, setPreferences] = useState<Preferences>({
    textSize: "Medium",
    askBeforeDiscard: true,
  });
  const [settings, setSettings] = useState(false);
  const [exporting, setExporting] = useState(false);
  // Documents are numbered from 1 in the order they were made; a number is never reused.
  const [documents, setDocuments] = useState<{
    readonly made: number;
    readonly open: readonly number[];
  }>({ made: 0, open: [] });
  const [lastClose, setLastClose] = useState("none");
  const [refusal, setRefusal] = useState("none");
  const newDocument = () =>
    setDocuments(({ made, open }) => ({
      made: made + 1,
      open: [...open, made + 1],
    }));
  const dropDocument = (id: number) =>
    setDocuments(({ made, open }) => ({
      made,
      open: open.filter((other) => other !== id),
    }));
  /** Drops a window its `<Window>` refused to open and says why. */
  const refused = (name: string, drop: () => void) => (message: string) => {
    drop();
    setRefusal(`${name}: ${message}`);
  };
  const open = [
    ...(settings ? ["Settings"] : []),
    ...documents.open.map((id) => `Draft ${id}`),
    ...(exporting ? ["Export"] : []),
  ];
  return (
    <Card number={45} title="Windows" accent={accents.sections}>
      <Text style={styles.caption}>
        Each button opens a native window that renders part of this card. The
        windows share its state: Settings changes every document.
      </Text>
      <KeyFact />
      <View style={styles.wrappingRow}>
        <NativeButton title="Settings…" onPress={() => setSettings(true)} />
        <NativeButton title="New document" onPress={newDocument} />
        <NativeButton title="Start export" onPress={() => setExporting(true)} />
      </View>
      <Text style={styles.caption}>
        {`Open: ${open.length ? open.join(", ") : "none"} · Last close: ${lastClose}`}
      </Text>
      <Text style={styles.caption}>{`Refused: ${refusal}`}</Text>
      {settings && (
        <Refusal onRefused={refused("Settings", () => setSettings(false))}>
          <SettingsWindow
            preferences={preferences}
            onChange={setPreferences}
            onClose={() => {
              setSettings(false);
              setLastClose("Settings");
            }}
          />
        </Refusal>
      )}
      {documents.open.map((id) => (
        <Refusal
          key={id}
          onRefused={refused(`Draft ${id}`, () => dropDocument(id))}
        >
          <DocumentWindow
            name={`Draft ${id}`}
            preferences={preferences}
            onClose={(how) => {
              dropDocument(id);
              setLastClose(`Draft ${id} ${how}`);
            }}
            onNew={newDocument}
          />
        </Refusal>
      ))}
      {exporting && (
        <Refusal onRefused={refused("Export", () => setExporting(false))}>
          <ExportWindow
            onFinish={() => {
              setExporting(false);
              setLastClose("Export finished");
            }}
          />
        </Refusal>
      )}
    </Card>
  );
}
