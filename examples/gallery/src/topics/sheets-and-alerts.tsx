import {
  Alert,
  Button,
  Modal,
  Sheet,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  row: { flexDirection: "row", alignItems: "center", gap: 12 },
  note: { color: "secondaryLabel" },
  sheet: { width: 320, gap: 12 },
  heading: { fontWeight: "bold" },
  actions: { flexDirection: "row", justifyContent: "flex-end", gap: 8 },
  scrim: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: "rgba(0, 0, 0, 0.3)",
  },
  card: {
    width: 300,
    padding: 24,
    gap: 12,
    borderRadius: 12,
    backgroundColor: "windowBackground",
  },
});

function RenamePlaylist(): ReactNode {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("Road trip");
  const [draft, setDraft] = useState(name);
  return (
    <View style={styles.row}>
      <Button
        title="Rename Playlist…"
        onPress={() => {
          setDraft(name);
          setOpen(true);
        }}
      />
      <Text style={styles.note}>{name}</Text>
      <Sheet
        visible={open}
        onRequestClose={() => setOpen(false)}
        accessibilityLabel="Rename playlist"
      >
        <View style={styles.sheet}>
          <Text style={styles.heading}>Rename playlist</Text>
          <TextInput
            autoFocus
            accessibilityLabel="Playlist name"
            value={draft}
            onChangeText={setDraft}
          />
          <View style={styles.actions}>
            <Button title="Cancel" onPress={() => setOpen(false)} />
            <Button
              title="Rename"
              isDefault
              disabled={draft.trim() === ""}
              onPress={() => {
                setName(draft.trim());
                setOpen(false);
              }}
            />
          </View>
        </View>
      </Sheet>
    </View>
  );
}

function DeletePhotos(): ReactNode {
  const [photos, setPhotos] = useState(3);
  return (
    <View style={styles.row}>
      <Button
        title="Delete Photos…"
        destructive
        disabled={photos === 0}
        onPress={() =>
          Alert.alert(
            `Delete ${photos} photos?`,
            "They are removed from all your devices. You can’t undo this.",
            [
              { text: "Cancel", style: "cancel" },
              {
                text: "Delete",
                style: "destructive",
                onPress: () => setPhotos(0),
              },
            ],
            { level: "warning" },
          )
        }
      />
      <Text style={styles.note}>{photos} photos selected</Text>
    </View>
  );
}

function WhatsNew(): ReactNode {
  const [open, setOpen] = useState(false);
  return (
    <View style={styles.row}>
      <Button title="Show What’s New" onPress={() => setOpen(true)} />
      <Modal
        transparent
        visible={open}
        onRequestClose={() => setOpen(false)}
        accessibilityLabel="What’s new"
      >
        <View style={styles.scrim}>
          <View style={styles.card}>
            <Text style={styles.heading}>New in this version</Text>
            <Text style={styles.note}>
              Albums can be shared with a link, and search finds text in your
              photos.
            </Text>
            <View style={styles.actions}>
              <Button
                title="Continue"
                variant="accent"
                onPress={() => setOpen(false)}
              />
            </View>
          </View>
        </View>
      </Modal>
    </View>
  );
}

export function SheetsAndAlerts(): ReactNode {
  return (
    <Page
      title="Sheets & alerts"
      summary="A sheet slides down from the title bar for a task that belongs to its window. An alert asks one question; a modal covers the window with your own panel."
    >
      <Example title="A sheet with a default button">
        <RenamePlaylist />
      </Example>
      <Example title="An alert before something that can’t be undone">
        <DeletePhotos />
      </Example>
      <Example title="A modal panel over the window">
        <WhatsNew />
      </Example>
    </Page>
  );
}
