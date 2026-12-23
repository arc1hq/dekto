import { Button, Sheet, StyleSheet, Text, TextInput, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { DEFAULT_SETTINGS, type Settings } from "./state.js";

const styles = StyleSheet.create({
  sheet: { width: 400, gap: 12 },
  title: { fontSize: 13, fontWeight: "bold" },
  label: { gap: 4 },
  note: { fontSize: 12, color: "secondaryLabel" },
  row: { flexDirection: "row", gap: 8, alignItems: "center" },
  key: { flex: 1, minWidth: 0 },
  buttons: { flexDirection: "row", gap: 8, justifyContent: "flex-end" },
});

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
  const [shown, setShown] = useState(false);
  return (
    <Sheet
      visible={visible}
      onRequestClose={onClose}
      // The next time it opens, the key is hidden again.
      onDismiss={() => setShown(false)}
      accessibilityLabel="Settings"
      style={styles.sheet}
    >
      <Text style={styles.title}>Settings</Text>
      <View style={styles.label}>
        <Text style={styles.note}>Address</Text>
        <TextInput
          autoFocus
          value={settings.address}
          onChangeText={(address) => onSettings({ address })}
          placeholder={DEFAULT_SETTINGS.address}
          accessibilityLabel="Address"
        />
      </View>
      <View style={styles.label}>
        <Text style={styles.note}>Model</Text>
        <TextInput
          value={settings.model}
          onChangeText={(model) => onSettings({ model })}
          placeholder={DEFAULT_SETTINGS.model}
          accessibilityLabel="Model"
        />
      </View>
      <View style={styles.label}>
        <Text style={styles.note}>API key</Text>
        <View style={styles.row}>
          <TextInput
            value={apiKey}
            onChangeText={onApiKey}
            secureTextEntry={!shown}
            placeholder="None"
            accessibilityLabel="API key"
            style={styles.key}
          />
          <Button
            title={shown ? "Hide" : "Show"}
            accessibilityLabel={shown ? "Hide API key" : "Show API key"}
            onPress={() => setShown(!shown)}
          />
        </View>
        <Text style={styles.note}>
          The key is kept in memory only, so enter it again after a restart. The
          demo server needs none.
        </Text>
      </View>
      <View style={styles.buttons}>
        <Button title="Done" isDefault onPress={onClose} />
      </View>
    </Sheet>
  );
}
