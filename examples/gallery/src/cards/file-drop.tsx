import { type FileDropEvent, Image, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, lightStyles, useStyles } from "../kit.js";

export function FileDropSection(): ReactNode {
  const styles = useStyles();
  const [outer, setOuter] = useState<FileDropEvent | null>(null);
  const [inner, setInner] = useState<FileDropEvent | null>(null);
  const [latest, setLatest] = useState<FileDropEvent | null>(null);
  const [error, setError] = useState("");
  const describe = (zone: string, drop: FileDropEvent | null) =>
    drop === null
      ? `${zone}: no files dropped`
      : `${zone}: ${drop.files.map((file) => file.name).join(", ") || "none"} · total: ${drop.total}${drop.total > drop.files.length ? ` · ${drop.total - drop.files.length} more not shown` : ""}`;
  const first = latest?.files[0];
  return (
    <Card number={29} title="File drop" accent={accents.hover}>
      <Text style={styles.caption}>
        Drag image files from Finder onto either zone. The innermost target
        wins. PNG and JPEG previews are supported; other files show a load
        error.
      </Text>
      <View
        accessibilityLabel="Outer file drop zone"
        style={{
          padding: 10,
          gap: 6,
          borderWidth: 2,
          borderColor: "#1098ad",
          backgroundColor: "#e3fafc",
        }}
        dropStyle={{ borderColor: "#e67700", backgroundColor: "#fff3bf" }}
        onFileDrop={(event) => {
          setOuter(event);
          setLatest(event);
          setError("");
        }}
      >
        <Text style={lightStyles.caption}>{describe("Outer", outer)}</Text>
        <View
          accessibilityLabel="Inner file drop zone"
          style={{
            padding: 10,
            borderWidth: 2,
            borderColor: "#4263eb",
            backgroundColor: "#edf2ff",
          }}
          dropStyle={{ borderColor: "#e67700", backgroundColor: "#ffe066" }}
          onFileDrop={(event) => {
            setInner(event);
            setLatest(event);
            setError("");
          }}
        >
          <Text style={lightStyles.caption}>{describe("Inner", inner)}</Text>
        </View>
      </View>
      {first ? (
        <Image
          key={first.handle}
          source={{ dropped: first.handle }}
          resizeMode="contain"
          // A declared ratio replaces the image's own: every preview box is 160 × 100.
          style={{ width: 160, aspectRatio: 16 / 10 }}
          onError={(event) => setError(`Preview error: ${event.code}`)}
        />
      ) : null}
      <Text style={styles.caption}>
        {error || "Preview: first file in the last drop"}
      </Text>
    </Card>
  );
}
