import { Text, TextInput, View } from "@dekto/core";
import { type ReactNode, useState } from "react";
import {
  accents,
  Card,
  counted,
  FIELD_BORDER,
  FIELD_LINE,
  FIELD_PADDING,
  lightStyles,
  useStyles,
} from "../kit.js";

const notesSeed = [
  "Notes wrap at the field's width and keep their line breaks. Up and Down move by the rows you see and remember the column across a short line; Option+Up and Option+Down jump between paragraphs.",
  "The field starts three lines tall, grows with its text up to eight lines and then scrolls inside. Page Up and Page Down move the caret by a screenful less one row.",
  "Cmd+Backspace deletes back to the start of the visual row. Enter adds a line here; Cmd+Enter would submit.",
].join("\n");

/** Lines the notes field keeps when its text is shorter. */
const NOTES_MIN_LINES = 3;

/** Messages the composer list keeps; older ones are counted, not shown. */
const SHOWN_MESSAGES = 4;

export function MultilineSection(): ReactNode {
  const styles = useStyles();
  const [notes, setNotes] = useState(notesSeed);
  const [messages, setMessages] = useState<readonly string[]>([]);
  const [draft, setDraft] = useState("");
  const send = () => {
    const message = draft.trim();
    if (message === "") return;
    setMessages((previous) => [...previous, message]);
    setDraft("");
  };
  const paragraphs = notes === "" ? 0 : notes.split("\n").length;
  const hidden = Math.max(0, messages.length - SHOWN_MESSAGES);
  return (
    <Card number={16} title="Multiline text" accent={accents.multiline}>
      <Text style={styles.caption}>
        Notes: Enter adds a line. Grows from 3 to 8 lines, then scrolls.
      </Text>
      <TextInput
        multiline
        maxNumberOfLines={8}
        defaultValue={notesSeed}
        onChangeText={setNotes}
        accessibilityLabel="Notes"
        style={[
          styles.field,
          // Only the maximum is a line count; the floor is a border-box height.
          {
            minHeight:
              NOTES_MIN_LINES * FIELD_LINE + 2 * (FIELD_PADDING + FIELD_BORDER),
          },
        ]}
        focusStyle={styles.fieldFocus}
      />
      <Text style={styles.caption}>
        {`${counted(paragraphs, "paragraph")} · ${counted(notes.length, "character")}`}
      </Text>
      <Text style={styles.caption}>
        Chat: Enter sends, Shift+Enter adds a line, at most 4 lines.
      </Text>
      <View style={styles.messages}>
        {hidden > 0 && (
          <Text style={styles.caption}>
            {counted(hidden, "earlier message")}
          </Text>
        )}
        {messages.length === 0 && (
          <Text style={styles.caption}>No messages yet.</Text>
        )}
        {messages.slice(-SHOWN_MESSAGES).map((message, index) => (
          <View
            // biome-ignore lint/suspicious/noArrayIndexKey: the list only appends, so a position names one message.
            key={hidden + index}
            style={styles.message}
          >
            <Text style={lightStyles.listText}>{message}</Text>
          </View>
        ))}
      </View>
      <TextInput
        multiline
        maxNumberOfLines={4}
        submitBehavior="submit"
        value={draft}
        onChangeText={setDraft}
        onSubmit={send}
        placeholder="Write a message"
        accessibilityLabel="Message"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <Text style={styles.caption}>
        {"Read-only: editable={false}. An assistive value set is refused."}
      </Text>
      <TextInput
        editable={false}
        defaultValue="Read-only value"
        accessibilityLabel="Read-only field"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <Text style={styles.caption}>
        Disabled: accessibilityState disabled (TextInput has no disabled prop).
        An assistive value set is refused.
      </Text>
      <TextInput
        defaultValue="Disabled value"
        accessibilityLabel="Disabled field"
        accessibilityState={{ disabled: true }}
        style={[styles.field, styles.fieldDisabled]}
        focusStyle={styles.fieldFocus}
      />
    </Card>
  );
}
