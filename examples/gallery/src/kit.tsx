/**
 * What every gallery card builds on: the Light and Dark sheets, the accent table, the
 * page's stacking breakpoint, the Card, Button, Chips and MenuTrigger components, and
 * `codeOf` for host rejections.
 * Only helpers two or more cards (or the page and a card) share live here; a card's
 * own constants stay in its file under `cards/`.
 */
import {
  Dimensions,
  Pressable,
  StyleSheet,
  Text,
  useColorScheme,
  View,
} from "@dekto/core";
import { type ReactNode, useSyncExternalStore } from "react";

/** Line height, padding and border of every multiline field. */
export const FIELD_LINE = 18;
export const FIELD_PADDING = 6;
export const FIELD_BORDER = 1;

/**
 * A disabled field's text, as an opaque grey: a disabled NSTextField greys only its
 * text and keeps its enabled border and fill (desk-16). AppKit draws it with
 * disabledControlTextColor, black at 63/255 in Light (255 - 63 = 192 on white; 190 on
 * screen) and white at 63/255 in Dark (30 x 192/255 + 63 = 85.6 on the 30 field; 86 on
 * screen). Opaque, the glyph cores land on 190 and 86 over either sheet's own field
 * fill. TextInput has no `disabled` prop to grey itself.
 */
const DISABLED_FIELD_TEXT = "#bebebe";
const DARK_DISABLED_FIELD_TEXT = "#565656";

/** A card's fill. Dark is NSBox's over the Dark window, read offscreen: 40 on 30. */
export const CARD_FILL = { light: "#ffffff", dark: "#282828" } as const;
/** Secondary text on Dark cards, the gallery header's Dark muted grey. */
const DARK_SECONDARY = "#a8a59c";
/**
 * A Dark field, as NSTextField draws its bezel (DARK-POLISH offscreen probe): an opaque
 * NSColor.textBackgroundColor fill, 30 on every surface, inside the material of a
 * popover too, and a line of grey 127 at 22/255, which is 47 on the 40 card. Dekto
 * draws the border over the field's own fill, so it takes the on-card value.
 */
const DARK_FIELD = "#1e1e1e";
const DARK_FIELD_BORDER = "#2f2f2f";

// Every section is a numbered, titled card with its own accent colour, so the same
// section can be found and compared on screen between two renderers.
export const lightStyles = StyleSheet.create({
  page: { flexGrow: 1, padding: 12, gap: 10, backgroundColor: "#f4f1ea" },
  header: { gap: 2 },
  title: { fontSize: 20, fontWeight: "bold", color: "#1d1b16" },
  subtitle: { fontSize: 12, color: "#5d584c" },
  columns: { flexDirection: "row", gap: 10, alignItems: "flex-start" },
  column: { flexGrow: 1, flexBasis: 0, minWidth: 0, gap: 10 },
  // Below the page's breakpoint: the columns stack, each the page's full width.
  stackedColumns: { gap: 10 },
  stackedColumn: { gap: 10 },
  card: {
    padding: 10,
    gap: 6,
    backgroundColor: CARD_FILL.light,
    borderWidth: 1,
    borderColor: "#d8d2c4",
    borderRadius: 8,
  },
  cardTitle: { fontSize: 13, fontWeight: "bold" },
  caption: { fontSize: 11, color: "#6b6556" },
  outlineRow: { height: 22, paddingTop: 4, fontSize: 12 },
  row: { flexDirection: "row", gap: 6, alignItems: "center" },
  // A row of controls that cannot shrink: a narrow card moves the last onto a new line.
  wrappingRow: {
    flexDirection: "row",
    flexWrap: "wrap",
    gap: 6,
    alignItems: "center",
  },
  track: {
    flexDirection: "row",
    height: 34,
    padding: 4,
    gap: 4,
    backgroundColor: "#eef3fb",
    borderRadius: 4,
  },
  chip: { width: 18, height: 18, borderRadius: 3 },
  button: {
    paddingHorizontal: 10,
    paddingVertical: 5,
    borderRadius: 6,
    backgroundColor: "#3b5bdb",
  },
  buttonLabel: { color: "#ffffff", fontSize: 12, fontWeight: "medium" },
  listText: { fontSize: 11, color: "#2b2a26" },
  link: { fontWeight: "bold" },
  pressable: {
    paddingHorizontal: 10,
    paddingVertical: 5,
    borderRadius: 6,
    backgroundColor: "#1098ad",
    cursor: "pointer",
  },
  pressableHover: { backgroundColor: "#0c8599" },
  pressablePressed: { backgroundColor: "#0b7285", opacity: 0.8 },
  stall: { backgroundColor: "#e03131" },
  stallHover: { backgroundColor: "#c92a2a" },
  stallPressed: { backgroundColor: "#a51111" },
  hoverLink: { color: "#1c7ed6", fontWeight: "bold", cursor: "pointer" },
  hoverLinkHover: { color: "#e64980" },
  grow: { padding: 4, borderRadius: 4, backgroundColor: "#e3fafc" },
  growHover: { paddingVertical: 12, backgroundColor: "#c5f6fa" },
  hoverRow: {
    flexDirection: "row",
    justifyContent: "space-between",
    paddingHorizontal: 6,
    paddingVertical: 3,
    backgroundColor: "#f8f9fa",
  },
  hoverRowHover: { backgroundColor: "#ffe066" },
  field: {
    fontSize: 13,
    lineHeight: FIELD_LINE,
    padding: FIELD_PADDING,
    borderWidth: FIELD_BORDER,
    borderColor: "#c9c2b2",
    borderRadius: 6,
    backgroundColor: "#fffdf8",
  },
  fieldFocus: { borderColor: "#5c940d" },
  // After `field`: a field whose accessibility state is disabled. Only its text changes.
  fieldDisabled: { color: DISABLED_FIELD_TEXT },
  // A fixed, unshrinking label column: no readout change can move a stepper.
  stepperValue: { fontSize: 13, width: 120, flexShrink: 0 },
  // After its stepper, so its changing width moves nothing that sits before it.
  stepperReadout: { fontSize: 13 },
  stepperField: {
    width: 36,
    fontSize: 13,
    paddingHorizontal: 4,
    paddingVertical: 2,
    borderWidth: 1,
    borderColor: "#c9c2b2",
    borderRadius: 4,
  },
  // Focus only recolours a border that is always there, so rows never shift.
  sectionFocusable: { borderWidth: 2, borderColor: "transparent" },
  sectionFocus: { borderColor: "#4263eb" },
  sectionButton: {
    paddingHorizontal: 8,
    paddingVertical: 3,
    borderRadius: 6,
    backgroundColor: "#1098ad",
    cursor: "pointer",
  },
  sectionFilter: {
    width: 110,
    fontSize: 12,
    paddingHorizontal: 6,
    paddingVertical: 3,
    borderWidth: 1,
    borderColor: "#c9c2b2",
    borderRadius: 6,
    backgroundColor: "#fffdf8",
  },
  // A Modal's dialog panel.
  dialog: { backgroundColor: "#ffffff" },
  body: { fontSize: 14, color: "#212529" },
  note: { fontSize: 12, color: "#495057" },
  error: { fontSize: 12, color: "#c92a2a" },
  mailRow: { fontSize: 12, color: "#2b2a26" },
  messages: { gap: 4, alignItems: "flex-end" },
  message: {
    maxWidth: "85%",
    paddingHorizontal: 8,
    paddingVertical: 4,
    borderRadius: 8,
    backgroundColor: "#ebfbee",
  },
});

/**
 * The Dark sheet: the page leaves the native window fill (30) showing, cards take
 * NSBox's Dark fill (40 on 30, read offscreen), body text takes the native label ink
 * and secondary text a light grey. Chips and fields with their own light fills keep
 * them; what sits on them keeps its dark ink.
 */
export const darkStyles = StyleSheet.create({
  ...lightStyles,
  page: { flexGrow: 1, padding: 12, gap: 10 },
  title: { fontSize: 20, fontWeight: "bold" },
  subtitle: { fontSize: 12, color: DARK_SECONDARY },
  card: { ...lightStyles.card, backgroundColor: CARD_FILL.dark },
  // An NSPanel's content fill, the Dark window colour (30), drawn offscreen.
  dialog: { backgroundColor: "#1e1e1e" },
  caption: { fontSize: 11, color: DARK_SECONDARY },
  listText: { fontSize: 11 },
  body: { fontSize: 14 },
  note: { fontSize: 12, color: DARK_SECONDARY },
  error: { fontSize: 12, color: "#ff6b6b" },
  mailRow: { fontSize: 12 },
  track: { ...lightStyles.track, backgroundColor: "#2c3440" },
  field: {
    ...lightStyles.field,
    borderColor: DARK_FIELD_BORDER,
    backgroundColor: DARK_FIELD,
  },
  fieldDisabled: { color: DARK_DISABLED_FIELD_TEXT },
  // Light leaves the white card under it; Dark takes the field fill, or the 47 line
  // would outline an unfilled box on the 40 card.
  stepperField: {
    ...lightStyles.stepperField,
    borderColor: DARK_FIELD_BORDER,
    backgroundColor: DARK_FIELD,
  },
  sectionFilter: {
    ...lightStyles.sectionFilter,
    borderColor: DARK_FIELD_BORDER,
    backgroundColor: DARK_FIELD,
  },
});

/**
 * `count` and its noun in agreement: `singular` for exactly 1, otherwise `plural`
 * (by default `singular` with an "s").
 */
export function counted(
  count: number,
  singular: string,
  plural = `${singular}s`,
): string {
  return `${count} ${count === 1 ? singular : plural}`;
}

/** The gallery sheet for the window's appearance; no scheme reads as Light. */
export function useStyles(): typeof lightStyles | typeof darkStyles {
  return useColorScheme() === "dark" ? darkStyles : lightStyles;
}

/**
 * Below this window width the page's three card columns stack into one. Side by side,
 * a card's content box is (width - 44) / 3 - 22 pt, 283 pt at 960 pt. Rows that cannot
 * shrink need most of that: the 240 pt ProgressBar and ComboBox, and card 17's two
 * stall buttons, which reach their card's padding at about 840 pt with the system
 * font. It stays clear of card 27's own 900 pt breakpoint, so resizing across that
 * demo changes only card 27. Stacked, each card is the window's width less 46 pt, so
 * at 300 pt every card keeps 254 pt.
 */
const STACK_BELOW = 960;

function subscribeToResize(onChange: () => void): () => void {
  const subscription = Dimensions.addEventListener("change", onChange);
  return () => subscription.remove();
}

function stackedNow(): boolean {
  return Dimensions.get("window").width < STACK_BELOW;
}

/**
 * Whether the page's card columns are stacked. Reads the window size as this one
 * boolean, so a resize rerenders the caller only when it crosses the breakpoint.
 */
export function useStacked(): boolean {
  return useSyncExternalStore(subscribeToResize, stackedNow);
}

export const accents = {
  flex: "#e8590c",
  box: "#2f9e44",
  sizing: "#1971c2",
  paint: "#9c36b5",
  opacity: "#c2255c",
  text: "#0c8599",
  press: "#5f3dc4",
  hidden: "#e67700",
  list: "#495057",
  scroll: "#087f5b",
  hover: "#1098ad",
  focus: "#a34b20",
  controls: "#2563eb",
  multiline: "#5c940d",
  sections: "#4c6ef5",
  segments: "#7048e8",
} as const;

/**
 * A rejection's `code` as text, or "unknown" without one. Read by name: a rejection can
 * come from another realm, where `instanceof Error` is false.
 */
export function codeOf(error: unknown): string {
  return typeof error === "object" && error !== null && "code" in error
    ? String(error.code)
    : "unknown";
}

/** `accent` mixed halfway to white: the accents and link inks are tuned for white cards. */
export function lifted(accent: string): string {
  const channel = (offset: number) =>
    Math.round(
      (Number.parseInt(accent.slice(offset, offset + 2), 16) + 255) / 2,
    )
      .toString(16)
      .padStart(2, "0");
  return `#${channel(1)}${channel(3)}${channel(5)}`;
}

export function Card(props: {
  number: number;
  title: string;
  accent: string;
  children: ReactNode;
}): ReactNode {
  const styles = useStyles();
  const accent = styles === darkStyles ? lifted(props.accent) : props.accent;
  return (
    <View style={[styles.card, { borderColor: accent }]}>
      <Text style={[styles.cardTitle, { color: accent }]}>
        {`${props.number} · ${props.title}`}
      </Text>
      {props.children}
    </View>
  );
}

export function Button(props: {
  label: string;
  onPress: () => void;
}): ReactNode {
  const styles = useStyles();
  return (
    <View style={styles.button} onPress={props.onPress}>
      <Text style={styles.buttonLabel}>{props.label}</Text>
    </View>
  );
}

export function Chips(props: { colour: string; count?: number }): ReactNode {
  const styles = useStyles();
  return Array.from({ length: props.count ?? 3 }, (_, index) => (
    <View
      // biome-ignore lint/suspicious/noArrayIndexKey: chips are fixed, positional decoration.
      key={index}
      style={[styles.chip, { backgroundColor: props.colour }]}
    />
  ));
}

/** Explicit labels let the headless gate find the same controls as the screen check. */
export function MenuTrigger(props: {
  label: string;
  onOpen: () => void;
}): ReactNode {
  const styles = useStyles();
  return (
    <Pressable
      accessibilityLabel={props.label}
      onPress={props.onOpen}
      onKeyDown={({ key }) => {
        if (key === "down" || key === "up") props.onOpen();
      }}
      style={styles.pressable}
      hoverStyle={styles.pressableHover}
      focusStyle={styles.sectionFocus}
    >
      <Text style={styles.buttonLabel}>{props.label}</Text>
    </Pressable>
  );
}
