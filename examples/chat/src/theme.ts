import { StyleSheet, useColorScheme } from "dekto";

const light = {
  window: "#ffffff",
  sidebar: "#f3f3f5",
  bubble: "#e9e9ee",
  field: "#ffffff",
  fieldBorder: "#c6c6cb",
  accent: "#007aff",
  secondary: "#6b6b70",
  failed: "#c42b1c",
  noticeFill: "#fff4ce",
};

const dark: typeof light = {
  window: "#1e1e1e",
  sidebar: "#28282a",
  bubble: "#3a3a3d",
  field: "#1e1e1e",
  fieldBorder: "#4a4a4d",
  accent: "#0a84ff",
  secondary: "#a1a1a6",
  failed: "#ff6961",
  noticeFill: "#4a3d12",
};

/** The background of a button that is not the one to press. Its title is always white. */
export const PLAIN_BUTTON = "#6e6e73";

const sheetOf = (colors: typeof light) =>
  StyleSheet.create({
    fill: { flex: 1, minWidth: 0, minHeight: 0 },
    window: { flex: 1, backgroundColor: colors.window },
    sidebar: { flex: 1, backgroundColor: colors.sidebar, padding: 8, gap: 8 },
    chatRow: { height: 32, paddingHorizontal: 8, justifyContent: "center" },
    chatTitle: { fontSize: 13 },
    message: { paddingHorizontal: 20, paddingVertical: 8 },
    question: {
      alignSelf: "flex-end",
      maxWidth: "80%",
      paddingHorizontal: 12,
      paddingVertical: 8,
      borderRadius: 12,
      backgroundColor: colors.bubble,
    },
    reply: { gap: 6, alignItems: "flex-start" },
    text: { fontSize: 14, lineHeight: 21 },
    empty: {
      margin: 20,
      fontSize: 14,
      color: colors.secondary,
      textAlign: "center",
    },
    note: { fontSize: 12, color: colors.secondary },
    failed: { fontSize: 12, color: colors.failed },
    jump: {
      position: "absolute",
      left: 0,
      right: 0,
      bottom: 12,
      alignItems: "center",
    },
    notice: {
      paddingHorizontal: 20,
      paddingVertical: 8,
      fontSize: 12,
      backgroundColor: colors.noticeFill,
    },
    composer: {
      flexDirection: "row",
      alignItems: "flex-end",
      gap: 8,
      paddingHorizontal: 20,
      paddingBottom: 16,
      paddingTop: 8,
    },
    sheet: { width: 400, gap: 12 },
    sheetTitle: { fontSize: 13, fontWeight: "bold" },
    label: { gap: 4 },
    row: { flexDirection: "row", gap: 8, alignItems: "center" },
    buttons: { flexDirection: "row", gap: 8, justifyContent: "flex-end" },
    field: {
      fontSize: 13,
      lineHeight: 18,
      padding: 6,
      borderWidth: 1,
      borderColor: colors.fieldBorder,
      borderRadius: 6,
      backgroundColor: colors.field,
    },
    fieldFocus: { borderColor: colors.accent },
  });

const styles = { light: sheetOf(light), dark: sheetOf(dark) };

/** The app's styles in the system's appearance. Dekto has no colours that follow it. */
export function useStyles(): (typeof styles)["light"] {
  return useColorScheme() === "dark" ? styles.dark : styles.light;
}
