import {
  Button,
  Clipboard,
  Dialogs,
  Files,
  Notifications,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  row: { flexDirection: "row", alignItems: "center", gap: 8 },
  column: { gap: 12 },
  note: { color: "secondaryLabel" },
  preview: { fontFamily: "monospace", fontSize: 12, color: "secondaryLabel" },
});

const NOTE = "Shopping\n- bread\n- oranges\n- coffee\n";

function TextFile(): ReactNode {
  const [status, setStatus] = useState("No file open.");
  const [preview, setPreview] = useState("");
  const open = async () => {
    const [picked] = (await Dialogs.open({ types: ["txt", "md"] })) ?? [];
    if (picked === undefined) return;
    const text = await Files.readText(picked.handle);
    setStatus(`${picked.name}, ${text.length} characters`);
    setPreview(text.slice(0, 120));
  };
  const save = async () => {
    const target = await Dialogs.save({ defaultName: "Shopping.txt" });
    if (target === null) return;
    await Files.writeText(target.handle, NOTE);
    setStatus(`Saved ${target.name}`);
  };
  const failed = (error: unknown) =>
    setStatus(error instanceof Error ? error.message : "That did not work.");
  return (
    <View style={styles.column}>
      <View style={styles.row}>
        <Button title="Open…" onPress={() => void open().catch(failed)} />
        <Button title="Save As…" onPress={() => void save().catch(failed)} />
        <Text style={styles.note}>{status}</Text>
      </View>
      {preview !== "" && <Text style={styles.preview}>{preview}</Text>}
    </View>
  );
}

function Reminder(): ReactNode {
  const [status, setStatus] = useState("");
  const remind = async () => {
    const permission = await Notifications.requestPermission();
    if (permission !== "granted") {
      setStatus("Notifications are off for this app in System Settings.");
      return;
    }
    await Notifications.post({ title: "Stretch", body: "Time to stand up." });
    setStatus("Sent.");
  };
  return (
    <View style={styles.row}>
      <Button
        title="Send a Notification"
        onPress={() =>
          void remind().catch((error: unknown) =>
            setStatus(error instanceof Error ? error.message : "Not sent."),
          )
        }
      />
      <Text style={styles.note}>{status}</Text>
    </View>
  );
}

function CopyLink(): ReactNode {
  const [copied, setCopied] = useState(false);
  return (
    <View style={styles.row}>
      <Button
        title={copied ? "Copied" : "Copy Link"}
        onPress={() =>
          void Clipboard.setString("https://example.com/albums/summer").then(
            () => setCopied(true),
            () => setCopied(false),
          )
        }
      />
      <Text style={styles.note}>https://example.com/albums/summer</Text>
    </View>
  );
}

export function FilesAndSystem(): ReactNode {
  return (
    <Page
      title="Files & system"
      summary="Open and save dialogs give the app the files a person picks. Notifications and the clipboard work as in any Mac app."
    >
      <Example title="Open and save a text file">
        <TextFile />
      </Example>
      <Example title="A notification">
        <Reminder />
      </Example>
      <Example title="The clipboard">
        <CopyLink />
      </Example>
    </Page>
  );
}
