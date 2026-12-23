import {
  ScrollView,
  StyleSheet,
  Text,
  useColorScheme,
  useTitlebar,
  useWindowDimensions,
  View,
} from "@dekto/core";
import type { ReactNode } from "react";
import type {
  ScreenData,
  ScreenExcerpt,
  ScreenMark,
  ScreenProblem,
  ScreenStack,
} from "./data.js";
import { fitExcerpt } from "./excerpt-fit.js";
import { LAYOUT } from "./layout.js";

const light = {
  background: "#ffffff",
  code: "#f5f5f5",
  line: "#dddddd",
  text: "#1d1d1f",
  muted: "#6e6e73",
  failure: "#c4001a",
};

const dark: typeof light = {
  background: "#1e1e1e",
  code: "#2a2a2a",
  line: "#3d3d3d",
  text: "#f0f0f0",
  muted: "#a1a1a6",
  failure: "#ff6961",
};

const NOTHING = "#00000000";

function useColors(): typeof light {
  return useColorScheme() === "dark" ? dark : light;
}

const styles = StyleSheet.create({
  page: { flex: 1, minHeight: 0 },
  scroll: { flex: 1, minHeight: 0 },
  content: { padding: LAYOUT.contentPadding, gap: 24 },
  problem: { gap: 10, minWidth: 0 },
  title: { fontSize: 12, lineHeight: 16, fontWeight: "semibold" },
  message: { fontSize: 15, lineHeight: 20 },
  messageStart: { fontWeight: "semibold" },
  excerpt: {
    borderRadius: 6,
    padding: LAYOUT.excerptPadding,
    gap: 6,
    minWidth: 0,
  },
  code: { flexDirection: "row", gap: LAYOUT.numberGap },
  numbers: { alignItems: "flex-end", flexShrink: 0 },
  source: { flex: 1, minWidth: 0 },
  // A mark at the end of the longest line is in view too.
  sourceContent: { paddingRight: LAYOUT.markWidth },
  small: { fontSize: LAYOUT.codeFontSize, lineHeight: 18 },
  // Code and its line numbers, so that columns line up and the mark sits under the
  // characters it marks.
  monospace: { fontFamily: "monospace" },
  marked: { fontWeight: "bold" },
  mark: {
    position: "absolute",
    top: 0,
    bottom: 0,
    left: 0,
    flexDirection: "row",
  },
  markPart: { flexShrink: 0 },
  underlined: { flexShrink: 0, minWidth: LAYOUT.markWidth },
  underline: {
    position: "absolute",
    left: 0,
    right: 0,
    bottom: 0,
    height: 2,
  },
  stack: { gap: 2, minWidth: 0 },
  footer: { paddingHorizontal: 16, paddingVertical: 10, gap: 10 },
  rule: { height: 1 },
});

/** What the window shows while the app cannot run. */
export function ErrorScreen({ data }: { data: ScreenData }): ReactNode {
  const colors = useColors();
  const titlebar = useTitlebar();
  return (
    <View
      style={[
        styles.page,
        {
          backgroundColor: colors.background,
          // Zero unless the app's window draws under its titlebar.
          paddingTop: titlebar.height,
        },
      ]}
    >
      <ScrollView style={styles.scroll} contentContainerStyle={styles.content}>
        {data.problems.map((problem, index) => (
          <Problem key={index} problem={problem} />
        ))}
        {data.omitted > 0 && (
          <Muted>{`… and ${data.omitted} more; the terminal shows all of them.`}</Muted>
        )}
      </ScrollView>
      <View style={[styles.rule, { backgroundColor: colors.line }]} />
      <View style={styles.footer}>
        <Muted>Save a fix to reload.</Muted>
      </View>
    </View>
  );
}

function Problem({ problem }: { problem: ScreenProblem }): ReactNode {
  const colors = useColors();
  const { title, message, excerpt, stack, componentStack, note } = problem;
  return (
    <View style={styles.problem}>
      <Text selectable style={[styles.title, { color: colors.failure }]}>
        {title}
      </Text>
      {message !== "" && <Message text={message} />}
      {note !== null && <Muted>{note}</Muted>}
      {excerpt !== null && <Excerpt excerpt={excerpt} />}
      {stack !== null && <Stack stack={stack} />}
      {componentStack !== null && (
        <Stack heading="React component stack" stack={componentStack} />
      )}
    </View>
  );
}

/** The first line says what is wrong; the others explain it. */
function Message({ text }: { text: string }): ReactNode {
  const end = text.indexOf("\n");
  const start = end === -1 ? text : text.slice(0, end);
  return (
    <Text selectable style={[styles.message, { color: useColors().text }]}>
      <Text style={styles.messageStart}>{start}</Text>
      {text.slice(start.length)}
    </Text>
  );
}

function Excerpt({ excerpt }: { excerpt: ScreenExcerpt }): ReactNode {
  const colors = useColors();
  const lines = fitExcerpt(excerpt.lines, useWindowDimensions().width);
  return (
    <View style={[styles.excerpt, { backgroundColor: colors.code }]}>
      <Text selectable style={[styles.small, { color: colors.muted }]}>
        {excerpt.place}
      </Text>
      <View style={styles.code}>
        <View style={styles.numbers} accessibilityElementsHidden>
          {lines.map(({ number, mark }) => (
            <Text
              key={number}
              style={[
                styles.small,
                styles.monospace,
                mark === null
                  ? { color: colors.muted }
                  : [styles.marked, { color: colors.failure }],
              ]}
            >
              {number}
            </Text>
          ))}
        </View>
        <ScrollView
          horizontal
          style={styles.source}
          contentContainerStyle={styles.sourceContent}
        >
          <View>
            {lines.map(({ number, text, mark }) => (
              <View key={number}>
                {mark !== null && <Mark mark={mark} color={colors.failure} />}
                <Text
                  selectable
                  style={[
                    styles.small,
                    styles.monospace,
                    { color: colors.text },
                  ]}
                >
                  {text === "" ? " " : text}
                </Text>
              </View>
            ))}
          </View>
        </ScrollView>
      </View>
    </View>
  );
}

/**
 * Underlines what is marked of the line it lies behind. Dekto has no underlined text, so the
 * line's own text, drawn in no colour in the same monospaced font, puts the underline in its
 * place and gives it its width, also where a character falls back to a wider font.
 */
function Mark(props: { mark: ScreenMark; color: string }): ReactNode {
  const { before, marked } = props.mark;
  const text = [
    styles.small,
    styles.monospace,
    styles.markPart,
    { color: NOTHING },
  ];
  return (
    <View style={styles.mark} accessibilityElementsHidden>
      <Text style={text}>{before}</Text>
      <View style={styles.underlined}>
        <Text style={text}>{marked}</Text>
        <View style={[styles.underline, { backgroundColor: props.color }]} />
      </View>
    </View>
  );
}

function Stack(props: { heading?: string; stack: ScreenStack }): ReactNode {
  const colors = useColors();
  const { heading, stack } = props;
  return (
    <View style={styles.stack}>
      {heading !== undefined && <Muted>{heading}</Muted>}
      {stack.frames !== "" && (
        <Text selectable style={[styles.small, { color: colors.text }]}>
          {stack.frames}
        </Text>
      )}
      {stack.more !== null && <Muted>{stack.more}</Muted>}
    </View>
  );
}

function Muted({ children }: { children: string }): ReactNode {
  return (
    <Text style={[styles.small, { color: useColors().muted }]}>{children}</Text>
  );
}
