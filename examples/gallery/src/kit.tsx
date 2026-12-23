import { StyleSheet, Text, View } from "@dekto/core";
import type { ReactNode } from "react";

// The few pieces every topic page shares. Nothing else is shared between topics.

const styles = StyleSheet.create({
  page: {
    maxWidth: 680,
    paddingHorizontal: 24,
    paddingTop: 24,
    paddingBottom: 24,
    gap: 24,
  },
  header: { gap: 8 },
  title: { fontSize: 26, fontWeight: "bold" },
  summary: { fontSize: 13, lineHeight: 18, color: "secondaryLabel" },
  example: { gap: 8 },
  exampleTitle: { fontSize: 13, fontWeight: "semibold" },
  stage: {
    borderWidth: 1,
    borderColor: "separator",
    borderRadius: 10,
    padding: 16,
    gap: 12,
  },
  row: { flexDirection: "row", alignItems: "flex-start", gap: 12 },
  label: {
    width: 112,
    lineHeight: 24,
    textAlign: "end",
    color: "secondaryLabel",
  },
  controls: {
    flex: 1,
    minWidth: 0,
    minHeight: 24,
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
  },
});

/** One topic: its title, one sentence about it, then its examples. */
export function Page(props: {
  readonly title: string;
  readonly summary: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <View style={styles.page}>
      <View style={styles.header}>
        <Text accessibilityRole="header" style={styles.title}>
          {props.title}
        </Text>
        <Text style={styles.summary}>{props.summary}</Text>
      </View>
      {props.children}
    </View>
  );
}

/** One example, under a short name, on a quiet framed stage. */
export function Example(props: {
  readonly title: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <View style={styles.example}>
      <Text accessibilityRole="header" style={styles.exampleTitle}>
        {props.title}
      </Text>
      <View style={styles.stage}>{props.children}</View>
    </View>
  );
}

/** A row of a form, as in a Mac settings window: a label on the left, then controls. */
export function Row(props: {
  readonly label?: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <View style={styles.row}>
      <Text style={styles.label}>{props.label ?? ""}</Text>
      <View style={styles.controls}>{props.children}</View>
    </View>
  );
}
