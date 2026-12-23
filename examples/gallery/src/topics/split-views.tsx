import { List, SplitView, StyleSheet, Text, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  split: { height: 240, margin: -16, borderRadius: 10 },
  list: { flex: 1 },
  mailbox: { height: 28, paddingHorizontal: 12, justifyContent: "center" },
  selected: { color: "selectedLabel" },
  message: { flex: 1, padding: 16, gap: 8 },
  subject: { fontSize: 15, fontWeight: "semibold" },
  from: { fontSize: 12, color: "secondaryLabel" },
  body: { lineHeight: 20 },
});

const MAILBOXES = [
  { id: "inbox", name: "Inbox", subject: "Lunch on Friday?", from: "Ana Lima" },
  { id: "drafts", name: "Drafts", subject: "Re: The garden plan", from: "You" },
  { id: "sent", name: "Sent", subject: "Photos from the lake", from: "You" },
  { id: "archive", name: "Archive", subject: "Your receipt", from: "Bookshop" },
];

function Mail(): ReactNode {
  const [box, setBox] = useState("inbox");
  const shown = MAILBOXES.find((mailbox) => mailbox.id === box);
  return (
    <SplitView style={styles.split}>
      <SplitView.Pane
        id="mailboxes"
        defaultSize={150}
        minSize={110}
        collapsible
      >
        <List
          style={styles.list}
          accessibilityLabel="Mailboxes"
          data={MAILBOXES}
          keyExtractor={(mailbox) => mailbox.id}
          itemExtent={28}
          selectionMode="single"
          allowsEmptySelection={false}
          selection={[box]}
          onSelectionChange={(selection) => {
            const [next] = selection.keys();
            if (next !== undefined) setBox(next);
          }}
          renderItem={({ item }) => (
            <View style={styles.mailbox}>
              <Text selectedStyle={styles.selected}>{item.name}</Text>
            </View>
          )}
        />
      </SplitView.Pane>
      <SplitView.Pane id="message" minSize={200}>
        <View style={styles.message}>
          <Text style={styles.subject}>{shown?.subject}</Text>
          <Text style={styles.from}>From {shown?.from}</Text>
          <Text style={styles.body}>
            Drag the line between the panes to resize them, or past its edge to
            hide the mailboxes.
          </Text>
        </View>
      </SplitView.Pane>
    </SplitView>
  );
}

export function SplitViews(): ReactNode {
  return (
    <Page
      title="Split views"
      summary="A split view puts panes side by side with a divider between them. Each pane has a size it keeps, a minimum and, if you like, a way to collapse."
    >
      <Example title="Mailboxes beside a message">
        <Mail />
      </Example>
    </Page>
  );
}
