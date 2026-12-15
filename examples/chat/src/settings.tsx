import { Button, Sheet, Text, TextInput, View, type ViewHandle } from "dekto";
import { type ReactNode, useRef, useState } from "react";
import { DEFAULT_SETTINGS, type Settings } from "./state.js";
import { PLAIN_BUTTON, useStyles } from "./theme.js";

interface SettingsSheetProps {
  readonly visible: boolean;
  readonly settings: Settings;
  readonly apiKey: string;
  readonly onSettings: (change: Partial<Settings>) => void;
  readonly onApiKey: (apiKey: string) => void;
  readonly onClose: () => void;
}

/** Each change holds at once, for the next message. */
export function SettingsSheet(props: SettingsSheetProps): ReactNode {
  const { visible, settings, apiKey, onSettings, onApiKey, onClose } = props;
  const styles = useStyles();
  const [shown, setShown] = useState(false);
  const keyField = useRef<ViewHandle>(null);
  return (
    <Sheet
      visible={visible}
      onRequestClose={onClose}
      // The next time it opens, the key is hidden again.
      onDismiss={() => setShown(false)}
      accessibilityLabel="Settings"
      style={styles.sheet}
    >
      <Text style={styles.sheetTitle}>Settings</Text>
      <View style={styles.label}>
        <Text style={styles.note}>Address</Text>
        <TextInput
          autoFocus
          value={settings.address}
          onChangeText={(address) => onSettings({ address })}
          onSubmit={onClose}
          placeholder={DEFAULT_SETTINGS.address}
          accessibilityLabel="Address"
          style={styles.field}
          focusStyle={styles.fieldFocus}
        />
      </View>
      <View style={styles.label}>
        <Text style={styles.note}>Model</Text>
        <TextInput
          value={settings.model}
          onChangeText={(model) => onSettings({ model })}
          onSubmit={onClose}
          placeholder={DEFAULT_SETTINGS.model}
          accessibilityLabel="Model"
          style={styles.field}
          focusStyle={styles.fieldFocus}
        />
      </View>
      <View style={styles.label}>
        <Text style={styles.note}>API key</Text>
        <View style={styles.row}>
          <TextInput
            ref={keyField}
            value={apiKey}
            onChangeText={onApiKey}
            onSubmit={onClose}
            secureTextEntry={!shown}
            placeholder="None"
            accessibilityLabel="API key"
            style={[styles.field, styles.fill]}
            focusStyle={styles.fieldFocus}
          />
          <Button
            title={shown ? "Hide" : "Show"}
            color={PLAIN_BUTTON}
            accessibilityLabel={shown ? "Hide API key" : "Show API key"}
            onPress={() => {
              setShown(!shown);
              // The press took focus from the field.
              keyField.current?.focus();
            }}
          />
        </View>
        <Text style={styles.note}>
          The key is kept in memory only, so enter it again after a restart. The
          demo server needs none.
        </Text>
      </View>
      <View style={styles.buttons}>
        <Button title="Done" variant="accent" onPress={onClose} />
      </View>
    </Sheet>
  );
}
