import { Button, Pressable, StyleSheet, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  message: { gap: 4 },
  heading: { fontWeight: "bold" },
  note: { color: "secondaryLabel" },
  actions: {
    flexDirection: "row",
    flexWrap: "wrap",
    gap: 8,
    alignItems: "center",
  },
  spacer: { flex: 1 },
  project: {
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
    padding: 8,
    borderRadius: 8,
  },
  projectHover: { backgroundColor: "fill" },
  icon: {
    width: 32,
    height: 32,
    borderRadius: 8,
    backgroundColor: "accent",
    alignItems: "center",
    justifyContent: "center",
  },
  initial: { color: "selectedLabel", fontWeight: "bold" },
  projectText: { flex: 1, gap: 4 },
  // The rows' own padding reaches into the frame, so their text lines up with the rest.
  projects: { margin: -8 },
});

function SaveChanges(): ReactNode {
  const [answer, setAnswer] = useState("");
  return (
    <>
      <View style={styles.message}>
        <Text style={styles.heading}>
          Do you want to save the changes made to “Trip notes”?
        </Text>
        <Text style={styles.note}>
          {answer || "Your changes will be lost if you don’t save them."}
        </Text>
      </View>
      <View style={styles.actions}>
        <Button title="Don’t Save" onPress={() => setAnswer("Not saved.")} />
        <View style={styles.spacer} />
        <Button title="Cancel" onPress={() => setAnswer("")} />
        <Button
          title="Save"
          variant="accent"
          onPress={() => setAnswer("Saved.")}
        />
      </View>
    </>
  );
}

function PlaylistActions(): ReactNode {
  const [songs, setSongs] = useState(12);
  return (
    <>
      <View style={styles.actions}>
        <Button title="Add Song" onPress={() => setSongs(songs + 1)} />
        <Button title="Shuffle" disabled={songs < 2} onPress={() => {}} />
        <Button
          title="Clear"
          variant="borderless"
          onPress={() => setSongs(0)}
        />
        <View style={styles.spacer} />
        <Button
          title="Delete Playlist"
          destructive
          onPress={() => setSongs(0)}
        />
      </View>
      <Text style={styles.note}>
        {songs === 0
          ? "The playlist is empty."
          : `${songs} songs in “Road trip”`}
      </Text>
    </>
  );
}

function RecentProject(props: { name: string; detail: string }): ReactNode {
  const [opened, setOpened] = useState(false);
  return (
    <Pressable
      style={styles.project}
      hoverStyle={styles.projectHover}
      accessibilityLabel={`Open ${props.name}`}
      onPress={() => setOpened(true)}
    >
      <View style={styles.icon}>
        <Text style={styles.initial}>{props.name.slice(0, 1)}</Text>
      </View>
      <View style={styles.projectText}>
        <Text>{props.name}</Text>
        <Text style={styles.note}>{opened ? "Opened" : props.detail}</Text>
      </View>
    </Pressable>
  );
}

export function Buttons(): ReactNode {
  return (
    <Page
      title="Buttons"
      summary="A push button starts an action. Give a window one accent button at most, for the action it is there for."
    >
      <Example title="A question before closing">
        <SaveChanges />
      </Example>
      <Example title="Disabled, borderless and destructive">
        <PlaylistActions />
      </Example>
      <Example title="Anything can be pressed">
        <View style={styles.projects}>
          <RecentProject name="Holiday photos" detail="Edited yesterday" />
          <RecentProject name="Quarterly report" detail="Edited last week" />
        </View>
      </Example>
    </Page>
  );
}
