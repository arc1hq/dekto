import {
  type LayoutEvent,
  Button as NativeButton,
  Pressable,
  ScrollView,
  type ScrollViewHandle,
  Sheet,
  StyleSheet,
  Text,
  TextInput,
  View,
  type ViewHandle,
} from "dekto";
import { type ReactNode, useRef, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

const refStyles = StyleSheet.create({
  heading: { fontSize: 15, fontWeight: "bold" },
  transcript: { height: 120, borderWidth: 1, borderColor: accents.scroll },
  lines: { padding: 6 },
  // Only as wide as its button, so the wheel beside it still reaches the transcript.
  jump: { position: "absolute", right: 8, bottom: 8 },
  // The height is fixed and the width is the card's: what the box says cannot resize it.
  measured: {
    height: 40,
    justifyContent: "center",
    alignItems: "center",
    borderWidth: 1,
    borderColor: accents.focus,
    borderRadius: 4,
  },
});

/** Mounted while the sheet shows, so `autoFocus` acts each time it opens. */
function FocusSheetBody(props: { onClose: () => void }): ReactNode {
  const styles = useStyles();
  const field = useRef<ViewHandle>(null);
  const [focused, setFocused] = useState(false);
  return (
    <>
      <Text style={refStyles.heading}>Focus from code</Text>
      <Text style={styles.caption}>
        The field has autoFocus, so it starts with focus although a button comes
        before it.
      </Text>
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Focus the field"
          onPress={() => field.current?.focus()}
        />
        {/* Not focusable: a focusable button takes focus as it is pressed, and the field
            would have lost it before `blur()` runs. */}
        <Pressable
          focusable={false}
          accessibilityLabel="Blur the field"
          onPress={() => field.current?.blur()}
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
          pressedStyle={styles.pressablePressed}
        >
          <Text style={styles.buttonLabel}>Blur the field</Text>
        </Pressable>
      </View>
      <TextInput
        ref={field}
        autoFocus
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        accessibilityLabel="Field with autoFocus"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <Text>
        {focused ? "The field has focus" : "The field does not have focus"}
      </Text>
      <NativeButton title="Close focus sheet" onPress={props.onClose} />
    </>
  );
}

function FocusDemo(): ReactNode {
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  return (
    <>
      <NativeButton title="Open focus sheet" onPress={() => setOpen(true)} />
      <Sheet
        visible={open}
        accessibilityLabel="Focus from code"
        onRequestClose={close}
        style={{ width: 340, gap: 10 }}
      >
        <FocusSheetBody onClose={close} />
      </Sheet>
    </>
  );
}

interface Line {
  readonly number: number;
  readonly text: string;
}

const FIRST_COUNT = 12;

/**
 * More than the transcript shows at once, so that it has an end to leave. One Text holds
 * them all: as twelve, they would cost the gallery's heap gate 28 KB more.
 */
const FIRST_LINES: readonly Line[] = [
  {
    number: FIRST_COUNT,
    text: Array.from(
      { length: FIRST_COUNT },
      (_, index) => `Line ${index + 1}`,
    ).join("\n"),
  },
];

function TranscriptDemo(): ReactNode {
  const styles = useStyles();
  const view = useRef<ScrollViewHandle>(null);
  const [lines, setLines] = useState(FIRST_LINES);
  const [atEnd, setAtEnd] = useState(true);
  return (
    <>
      <Text style={styles.caption}>
        The transcript stays at its end while lines come or grow. Scroll up and
        it stays where you are.
      </Text>
      <View>
        <ScrollView
          ref={view}
          stickToEnd
          onAtEndChange={setAtEnd}
          style={refStyles.transcript}
          contentContainerStyle={refStyles.lines}
        >
          {lines.map((line) => (
            <Text key={line.number}>{line.text}</Text>
          ))}
        </ScrollView>
        {!atEnd && (
          <View style={refStyles.jump}>
            <NativeButton
              title="Jump to latest"
              onPress={() => view.current?.scrollToEnd({ animated: true })}
            />
          </View>
        )}
      </View>
      <View style={styles.wrappingRow}>
        <NativeButton
          title="Add a line"
          onPress={() =>
            setLines((all) => {
              const number = FIRST_COUNT + all.length;
              return [...all, { number, text: `Line ${number}` }];
            })
          }
        />
        <NativeButton
          title="Grow the last line"
          onPress={() =>
            setLines((all) =>
              all.map((line) =>
                line === all.at(-1)
                  ? { ...line, text: `${line.text} and a few more words` }
                  : line,
              ),
            )
          }
        />
        <NativeButton
          title="Scroll to top"
          onPress={() => view.current?.scrollTo({ y: 0 })}
        />
        <NativeButton
          title="Scroll to top, animated"
          onPress={() => view.current?.scrollTo({ y: 0, animated: true })}
        />
      </View>
    </>
  );
}

/** Keeps its size to itself, so that a resize renders this box and not the card. */
function MeasuredBox(): ReactNode {
  const [size, setSize] = useState("Not laid out yet");
  const measure = ({ nativeEvent: { layout } }: LayoutEvent) =>
    setSize(`${layout.width} × ${layout.height} pt`);
  return (
    <View style={refStyles.measured} onLayout={measure}>
      <Text>{size}</Text>
    </View>
  );
}

/** What a `ref` and `onLayout` do; docs/refs-and-layout.md is the guide. */
export function RefsSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={52} title="Refs, scrolling and layout" accent={accents.focus}>
      <FocusDemo />
      <TranscriptDemo />
      <Text style={styles.caption}>
        onLayout tells this box its size. Resize the window to change it.
      </Text>
      <MeasuredBox />
    </Card>
  );
}
