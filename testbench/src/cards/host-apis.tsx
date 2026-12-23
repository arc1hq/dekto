import {
  Clipboard,
  Linking,
  Button as NativeButton,
  Text,
  useColorScheme,
  useWindowDimensions,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function HostApisSection(): ReactNode {
  const styles = useStyles();
  // This small toolbar card owns the subscriptions; Gallery and list cards do not.
  const { width } = useWindowDimensions();
  const scheme = useColorScheme();
  const compact = width < 900;
  const [copy, setCopy] = useState("Copy: ready");
  const [read, setRead] = useState("Read: ready");
  const [query, setQuery] = useState("Can open: ready");
  const [open, setOpen] = useState("Open: ready");
  const errorCode = (error: unknown): string =>
    typeof error === "object" && error !== null && "code" in error
      ? String(error.code)
      : "unknown_error";
  return (
    <Card number={27} title="Host APIs" accent={accents.controls}>
      <View style={{ flexDirection: compact ? "column" : "row", gap: 6 }}>
        <View
          style={{
            width: 18,
            height: 18,
            borderRadius: 3,
            backgroundColor: scheme === "dark" ? "#495057" : "#dee2e6",
          }}
        />
        <Text style={styles.caption}>
          {`Host toolbar: ${compact ? "compact" : "regular"}`}
        </Text>
        <Text
          style={styles.caption}
        >{`Color scheme: ${scheme ?? "unknown"}`}</Text>
      </View>
      <View style={{ gap: 6 }}>
        <NativeButton
          title="Copy sample text"
          onPress={() => {
            setCopy("Copy: pending");
            Clipboard.setString("Hello from Dekto Host APIs").then(
              () => setCopy("Copy: submitted (best effort)"),
              (error: unknown) => setCopy(`Copy: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{copy}</Text>
        <NativeButton
          title="Read clipboard"
          onPress={() => {
            setRead("Read: pending");
            Clipboard.getString().then(
              () => setRead("Read: completed"),
              (error: unknown) => setRead(`Read: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{read}</Text>
        <NativeButton
          title="Can open https://example.com?"
          onPress={() => {
            setQuery("Can open: pending");
            Linking.canOpenURL("https://example.com").then(
              (available) => setQuery(`Can open: ${available}`),
              (error: unknown) => setQuery(`Can open: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{query}</Text>
        <NativeButton
          title="Open https://example.com"
          onPress={() => {
            setOpen("Open: pending");
            Linking.openURL("https://example.com").then(
              () => setOpen("Open: accepted by OS"),
              (error: unknown) => setOpen(`Open: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{open}</Text>
      </View>
    </Card>
  );
}
