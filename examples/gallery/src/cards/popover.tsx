import { Button as NativeButton, Popover, Text, TextInput, View } from "dekto";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function PopoverSection(): ReactNode {
  const styles = useStyles();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("Untitled");
  const [draft, setDraft] = useState(name);
  const [status, setStatus] = useState("none");
  const close = (reason: string) => {
    setOpen(false);
    setStatus(reason);
  };
  const save = () => {
    setName(draft);
    close("saved");
  };
  return (
    <Card number={31} title="Popover" accent={accents.controls}>
      <Text style={styles.caption}>
        Rename opens a short form in a popover. Tab moves between its controls
        and wraps inside it; Escape or a press outside closes it and focus
        returns to the button.
      </Text>
      <View style={styles.row}>
        <Popover
          visible={open}
          anchor={
            <NativeButton
              title="Rename…"
              onPress={() => {
                setDraft(name);
                setOpen(true);
              }}
            />
          }
          offset={4}
          onRequestClose={() => close("dismissed")}
          accessibilityLabel="Rename"
          style={{ width: 240, gap: 8 }}
        >
          <Text>Name</Text>
          <TextInput
            value={draft}
            onChangeText={setDraft}
            onSubmit={save}
            accessibilityLabel="Name"
            style={styles.field}
            focusStyle={styles.fieldFocus}
          />
          <View style={[styles.row, { justifyContent: "flex-end" }]}>
            <NativeButton
              title="Cancel"
              color="#868e96"
              onPress={() => close("cancelled")}
            />
            <NativeButton title="Save" variant="accent" onPress={save} />
          </View>
        </Popover>
      </View>
      <Text
        style={styles.caption}
      >{`Name: ${name} · Last close: ${status}`}</Text>
    </Card>
  );
}
