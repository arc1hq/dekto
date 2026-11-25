import type { ReactNode } from "react";
import {
  ScrollView,
  StyleSheet,
  Text,
  useColorScheme,
  useTitlebar,
  View,
} from "tansy";
import type {
  ScreenData,
  ScreenExcerpt,
  ScreenProblem,
  ScreenStack,
} from "./data.js";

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
  content: { padding: 16, gap: 24 },
  problem: { gap: 10, minWidth: 0 },
  title: { fontSize: 12, lineHeight: 16, fontWeight: "semibold" },
  message: { fontSize: 15, lineHeight: 20, fontWeight: "semibold" },
  excerpt: { borderRadius: 6, padding: 10, gap: 6, minWidth: 0 },
  code: { flexDirection: "row", gap: 10 },
  numbers: { alignItems: "flex-end" },
  small: { fontSize: 12, lineHeight: 18 },
  marked: { fontSize: 12, lineHeight: 18, fontWeight: "bold" },
  caretRow: { fontSize: 12, lineHeight: 12 },
  caret: { fontWeight: "bold" },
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
      {message !== "" && (
        <Text selectable style={[styles.message, { color: colors.text }]}>
          {message}
        </Text>
      )}
      {note !== null && <Muted>{note}</Muted>}
      {excerpt !== null && <Excerpt excerpt={excerpt} />}
      {stack !== null && <Stack stack={stack} />}
      {componentStack !== null && (
        <Stack heading="React component stack" stack={componentStack} />
      )}
    </View>
  );
}

function Excerpt({ excerpt }: { excerpt: ScreenExcerpt }): ReactNode {
  const colors = useColors();
  return (
    <View style={[styles.excerpt, { backgroundColor: colors.code }]}>
      <Text selectable style={[styles.small, { color: colors.muted }]}>
        {excerpt.place}
      </Text>
      <ScrollView horizontal>
        <View style={styles.code}>
          <View style={styles.numbers} accessibilityElementsHidden>
            {excerpt.lines.map(({ number, beforePlace }) =>
              beforePlace === null ? (
                <Text
                  key={number}
                  style={[styles.small, { color: colors.muted }]}
                >
                  {number}
                </Text>
              ) : (
                <View key={number}>
                  <Text style={[styles.marked, { color: colors.failure }]}>
                    {number}
                  </Text>
                  <Text style={styles.caretRow}> </Text>
                </View>
              ),
            )}
          </View>
          <View>
            {excerpt.lines.map(({ number, text, beforePlace }) => (
              <View key={number}>
                <Text selectable style={[styles.small, { color: colors.text }]}>
                  {text === "" ? " " : text}
                </Text>
                {beforePlace !== null && (
                  <Caret beforePlace={beforePlace} color={colors.failure} />
                )}
              </View>
            ))}
          </View>
        </View>
      </ScrollView>
    </View>
  );
}

/**
 * Tansy has no monospaced font, so the caret is pushed into place by the same text as in the
 * line above it, drawn in no colour.
 */
function Caret(props: { beforePlace: string; color: string }): ReactNode {
  return (
    <View accessibilityElementsHidden>
      <Text style={[styles.caretRow, { color: NOTHING }]}>
        {props.beforePlace}
        <Text style={[styles.caret, { color: props.color }]}>^</Text>
      </Text>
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
