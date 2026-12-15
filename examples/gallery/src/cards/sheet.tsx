import {
  Alert,
  Checkbox,
  Button as NativeButton,
  Picker,
  ScrollView,
  Sheet,
  Text,
  TextInput,
  useColorScheme,
  View,
} from "dekto";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { sizeChoices } from "../size-choices.js";

/** Taller than the gallery's 860 pt window, so the panel hits its margin cap. */
const TALL_CONTENT_HEIGHT = 1_200;

function RenameSheetBody(props: {
  draft: string;
  onDraftChange: (draft: string) => void;
  tall: boolean;
  onCancel: () => void;
  onDone: () => void;
}): ReactNode {
  const styles = useStyles();
  const [size, setSize] = useState<string | number>("Medium");
  const [alertResult, setAlertResult] = useState("none");
  // Sheet's default panel is #1e1e1e in Dark, so this content keeps its own inks
  // rather than the gallery's pinned black (./ink.tsx).
  const dark = useColorScheme() === "dark";
  const ink = { color: dark ? "#f1f3f5" : "#1d1b16" };
  const muted = [styles.caption, dark && { color: "#adb5bd" }];
  return (
    <>
      <Text style={[{ fontSize: 15, fontWeight: "bold" }, ink]}>
        Rename document
      </Text>
      <Text style={muted}>
        Return in the field or Done renames; Cancel, Escape or Cmd+. keep the
        old name.
      </Text>
      {/* The first focusable node in the sheet, so modal initial focus lands here. */}
      <TextInput
        value={props.draft}
        onChangeText={props.onDraftChange}
        onSubmit={props.onDone}
        accessibilityLabel="Document name"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <Picker
        accessibilityLabel="Sheet size"
        selectedValue={size}
        onValueChange={setSize}
      >
        {sizeChoices}
      </Picker>
      <NativeButton
        title="Show alert…"
        onPress={() =>
          Alert.alert(
            "Alert over a sheet",
            "The sheet stays open underneath.",
            [{ text: "OK", onPress: () => setAlertResult("OK") }],
            {
              onError: (error: Error) =>
                setAlertResult(`failed: ${error.message}`),
            },
          )
        }
      />
      <Text style={muted}>{`Alert: ${alertResult}`}</Text>
      {props.tall && (
        // The viewport shrinks; its child must keep its height to exercise scrolling.
        <ScrollView style={{ flexShrink: 1 }}>
          <View
            style={{
              height: TALL_CONTENT_HEIGHT,
              flexShrink: 0,
              justifyContent: "space-between",
              padding: 6,
              borderWidth: 1,
              borderColor: accents.controls,
              borderRadius: 6,
            }}
          >
            <Text style={muted}>Top of 1,200 pt content</Text>
            <Text style={muted}>Bottom of 1,200 pt content</Text>
          </View>
        </ScrollView>
      )}
      <View style={[styles.row, { justifyContent: "flex-end" }]}>
        <NativeButton title="Cancel" color="#868e96" onPress={props.onCancel} />
        <NativeButton title="Done" variant="accent" onPress={props.onDone} />
      </View>
    </>
  );
}

export function SheetSection(): ReactNode {
  const styles = useStyles();
  const [open, setOpen] = useState(false);
  const [tall, setTall] = useState(false);
  const [name, setName] = useState("Untitled");
  const [draft, setDraft] = useState(name);
  const [reason, setReason] = useState("none");
  const [dismissed, setDismissed] = useState(false);
  const close = (why: string) => {
    setOpen(false);
    setReason(why);
  };
  return (
    <Card number={38} title="Sheet" accent={accents.controls}>
      <Text style={styles.caption}>
        A Dekto sheet beside card 21's native alert sheet. Tab wraps inside it;
        the Picker and the alert open over it, and Cmd+W stays withdrawn.
      </Text>
      <Checkbox value={tall} onValueChange={setTall}>
        <Text style={{ fontSize: 13 }}>Tall content</Text>
      </Checkbox>
      <NativeButton
        title="Show sheet"
        onPress={() => {
          setDraft(name);
          setDismissed(false);
          setOpen(true);
        }}
      />
      <Text style={styles.caption}>
        {`Name: ${name} · Last close: ${reason}${dismissed ? " · dismissed" : ""}`}
      </Text>
      {/* Sheet mounts its layer only while open and until native reports dismissal. */}
      <Sheet
        visible={open}
        accessibilityLabel="Rename document"
        onRequestClose={() => close("Escape or Cmd+.")}
        onDismiss={() => setDismissed(true)}
        style={{ width: 360, gap: 10 }}
      >
        <RenameSheetBody
          draft={draft}
          onDraftChange={setDraft}
          tall={tall}
          onCancel={() => close("Cancel")}
          onDone={() => {
            setName(draft);
            close("Done");
          }}
        />
      </Sheet>
    </Card>
  );
}
