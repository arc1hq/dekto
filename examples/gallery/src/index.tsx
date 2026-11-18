import { type ReactNode, useMemo, useRef, useState } from "react";
import {
  ActivityIndicator,
  Alert,
  Checkbox,
  Clipboard,
  ComboBox,
  DateCalendar,
  DatePicker,
  DisclosureGroup,
  SearchField,
  type FileDropEvent,
  Image,
  Linking,
  List,
  type ListHandle,
  type ListSelection,
  Menu,
  OutlineList,
  type OutlineListProps,
  Modal,
  Button as NativeButton,
  Picker,
  Popover,
  Pressable,
  ProgressBar,
  RadioGroup,
  render,
  ScrollView,
  type Section,
  SectionList,
  type SectionListHandle,
  SegmentedControl,
  Sheet,
  Slider,
  SplitView,
  Stepper,
  Table,
  TableText,
  type TableColumn,
  type TableHandle,
  type SortDescriptor,
  type SplitViewHandle,
  type SplitPaneState,
  StyleSheet,
  Switch,
  Tabs,
  Text,
  TextInput,
  Toolbar,
  ToolbarItem,
  ToolbarSpacer,
  useColorScheme,
  useMenuBar,
  useWindowDimensions,
  useWindowTitle,
  View,
  type ViewStyle,
} from "tansy";
import { pinnedInk } from "./ink.js";

/** Line height, padding and border of every multiline field. */
const FIELD_LINE = 18;
const FIELD_PADDING = 6;
const FIELD_BORDER = 1;

/** NSBox's Dark fill over the Dark window, read offscreen: 40 on 30. */
const DARK_CARD = "#282828";
/** Secondary text on Dark cards, the gallery header's Dark muted grey. */
const DARK_SECONDARY = "#a8a59c";
/**
 * A Dark field, as NSTextField draws its bezel (DARK-POLISH offscreen probe): an opaque
 * NSColor.textBackgroundColor fill, 30 on every surface, inside the material of a
 * popover too, and a line of grey 127 at 22/255, which is 47 on the 40 card. Tansy
 * draws the border over the field's own fill, so it takes the on-card value.
 */
const DARK_FIELD = "#1e1e1e";
const DARK_FIELD_BORDER = "#2f2f2f";

// Every section is a numbered, titled card with its own accent colour, so the same
// section can be found and compared on screen between two renderers.
const lightStyles = StyleSheet.create({
  page: { flexGrow: 1, padding: 12, gap: 10, backgroundColor: "#f4f1ea" },
  header: { gap: 2 },
  title: { fontSize: 20, fontWeight: "bold", color: "#1d1b16" },
  subtitle: { fontSize: 12, color: "#5d584c" },
  columns: { flexDirection: "row", gap: 10, alignItems: "flex-start" },
  column: { flexGrow: 1, flexBasis: 0, minWidth: 0, gap: 10 },
  card: {
    padding: 10,
    gap: 6,
    backgroundColor: "#ffffff",
    borderWidth: 1,
    borderColor: "#d8d2c4",
    borderRadius: 8,
  },
  cardTitle: { fontSize: 13, fontWeight: "bold" },
  caption: { fontSize: 11, color: "#6b6556" },
  outlineRow: { height: 22, paddingTop: 4, fontSize: 12 },
  row: { flexDirection: "row", gap: 6, alignItems: "center" },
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
const darkStyles = StyleSheet.create({
  ...lightStyles,
  page: { flexGrow: 1, padding: 12, gap: 10 },
  title: { fontSize: 20, fontWeight: "bold" },
  subtitle: { fontSize: 12, color: DARK_SECONDARY },
  card: { ...lightStyles.card, backgroundColor: DARK_CARD },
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

/** The gallery sheet for the window's appearance; no scheme reads as Light. */
function useStyles(): typeof lightStyles | typeof darkStyles {
  return useColorScheme() === "dark" ? darkStyles : lightStyles;
}

const accents = {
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

/** `accent` mixed halfway to white: the accents and link inks are tuned for white cards. */
function lifted(accent: string): string {
  const channel = (offset: number) =>
    Math.round(
      (Number.parseInt(accent.slice(offset, offset + 2), 16) + 255) / 2,
    )
      .toString(16)
      .padStart(2, "0");
  return `#${channel(1)}${channel(3)}${channel(5)}`;
}

function Card(props: {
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

function Button(props: { label: string; onPress: () => void }): ReactNode {
  const styles = useStyles();
  return (
    <View style={styles.button} onPress={props.onPress}>
      <Text style={styles.buttonLabel}>{props.label}</Text>
    </View>
  );
}

function Chips(props: { colour: string; count?: number }): ReactNode {
  const styles = useStyles();
  return Array.from({ length: props.count ?? 3 }, (_, index) => (
    <View
      // biome-ignore lint/suspicious/noArrayIndexKey: chips are fixed, positional decoration.
      key={index}
      style={[styles.chip, { backgroundColor: props.colour }]}
    />
  ));
}

const justifications = [
  "flex-start",
  "center",
  "flex-end",
  "space-between",
  "space-around",
  "space-evenly",
] as const;
const alignments = ["flex-start", "center", "flex-end", "stretch"] as const;

function FlexSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card
      number={1}
      title="Direction, justify, align, gap"
      accent={accents.flex}
    >
      {justifications.map((justify) => (
        <View key={justify} style={styles.row}>
          <Text style={[styles.caption, { width: 92 }]}>{justify}</Text>
          <View
            style={[styles.track, { flexGrow: 1, justifyContent: justify }]}
          >
            <Chips colour={accents.flex} />
          </View>
        </View>
      ))}
      <View style={[styles.row, { alignItems: "stretch" }]}>
        {alignments.map((align) => (
          <View
            key={align}
            style={{
              flexGrow: 1,
              height: 64,
              padding: 4,
              gap: 3,
              alignItems: align,
              backgroundColor: "#fff4e6",
              borderRadius: 4,
            }}
          >
            <Text style={lightStyles.caption}>{align}</Text>
            <View
              style={{
                height: 10,
                minWidth: 22,
                backgroundColor: accents.flex,
              }}
            />
          </View>
        ))}
      </View>
      <View
        style={[styles.track, { flexDirection: "column", height: 60, gap: 8 }]}
      >
        <View style={{ height: 8, backgroundColor: "#ffa94d" }} />
        <View style={{ height: 8, backgroundColor: "#fd7e14" }} />
        <View style={{ height: 8, backgroundColor: accents.flex }} />
      </View>
    </Card>
  );
}

function BoxSection(): ReactNode {
  return (
    <Card
      number={2}
      title="Padding, margin, sizes, min/max"
      accent={accents.box}
    >
      <View style={{ flexDirection: "row", gap: 8, alignItems: "flex-start" }}>
        <View style={{ padding: 12, backgroundColor: "#d3f9d8" }}>
          <View
            style={{ width: 24, height: 24, backgroundColor: accents.box }}
          />
        </View>
        <View
          style={{
            paddingTop: 2,
            paddingRight: 16,
            paddingBottom: 8,
            paddingLeft: 4,
            backgroundColor: "#b2f2bb",
          }}
        >
          <View
            style={{ width: 24, height: 24, backgroundColor: accents.box }}
          />
        </View>
        <View style={{ backgroundColor: "#ebfbee", padding: 4 }}>
          <View
            style={{
              marginLeft: -8,
              marginTop: 6,
              width: 30,
              height: 18,
              backgroundColor: "#37b24d",
            }}
          />
        </View>
      </View>
      <View style={{ height: 22, backgroundColor: "#ebfbee" }}>
        <View
          style={{ width: "50%", height: "100%", backgroundColor: "#69db7c" }}
        />
      </View>
      <View style={{ flexDirection: "row", gap: 4, height: 22 }}>
        <View
          style={{ width: 300, maxWidth: "30%", backgroundColor: "#8ce99a" }}
        />
        <View style={{ width: 4, minWidth: 60, backgroundColor: "#51cf66" }} />
        <View
          style={{
            minHeight: 30,
            maxHeight: 14,
            width: 40,
            backgroundColor: "#2b8a3e",
          }}
        />
      </View>
    </Card>
  );
}

function SizingSection(): ReactNode {
  const bar = (style: ViewStyle, colour: string, label: string) => (
    <View
      style={[
        {
          height: 20,
          justifyContent: "center",
          paddingLeft: 4,
          backgroundColor: colour,
        },
        style,
      ]}
    >
      <Text style={{ fontSize: 10, color: "#ffffff" }}>{label}</Text>
    </View>
  );
  return (
    <Card number={3} title="Grow, shrink, basis" accent={accents.sizing}>
      <View style={{ flexDirection: "row", gap: 4 }}>
        {bar({ flexGrow: 1 }, "#74c0fc", "grow 1")}
        {bar({ flexGrow: 2 }, "#339af0", "grow 2")}
        {bar({ flexGrow: 3 }, accents.sizing, "grow 3")}
      </View>
      <View style={{ flexDirection: "row", gap: 4, width: 220 }}>
        {bar({ width: 140, flexShrink: 0 }, "#1864ab", "shrink 0")}
        {bar({ width: 140, flexShrink: 1 }, "#4dabf7", "shrink 1")}
      </View>
      <View style={{ flexDirection: "row", gap: 4 }}>
        {bar({ flexBasis: 60 }, "#a5d8ff", "basis 60")}
        {bar({ flexBasis: "40%" }, "#1c7ed6", "basis 40%")}
        {bar({ flex: 1 }, "#228be6", "flex 1")}
      </View>
    </Card>
  );
}

function PaintSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={4} title="Backgrounds, borders, radii" accent={accents.paint}>
      <View style={[styles.row, { gap: 10 }]}>
        <View style={{ width: 44, height: 44, backgroundColor: "#e599f7" }} />
        <View
          style={{
            width: 44,
            height: 44,
            borderWidth: 2,
            borderColor: accents.paint,
          }}
        />
        <View
          style={{
            width: 44,
            height: 44,
            borderWidth: 4,
            borderColor: "#862e9c",
            borderRadius: 10,
            backgroundColor: "#f3d9fa",
          }}
        />
        <View
          style={{
            width: 44,
            height: 44,
            borderRadius: 22,
            backgroundColor: "#be4bdb",
          }}
        />
        <View
          style={{
            width: 70,
            height: 24,
            borderRadius: 40,
            backgroundColor: "#da77f2",
          }}
        />
        <View
          style={{
            width: 44,
            height: 44,
            borderWidth: 6,
            borderColor: "#cc5de880",
            backgroundColor: "#7048e840",
          }}
        />
      </View>
      <Text style={styles.caption}>
        filled · 2pt outline · 4pt rounded · circle · pill (radius clamped) ·
        translucent
      </Text>
    </Card>
  );
}

function OpacitySection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={5} title="Opacity stacking" accent={accents.opacity}>
      <View style={[styles.row, { gap: 10 }]}>
        {[1, 0.75, 0.5, 0.25].map((opacity) => (
          <View
            key={opacity}
            style={{
              width: 52,
              height: 52,
              padding: 6,
              opacity,
              backgroundColor: accents.opacity,
            }}
          >
            <View
              style={{ flexGrow: 1, opacity: 0.5, backgroundColor: "#ffffff" }}
            />
          </View>
        ))}
        <View style={{ opacity: 0.5, padding: 6, backgroundColor: "#ffdeeb" }}>
          <Text style={{ fontSize: 13, color: "#a61e4d", opacity: 0.6 }}>
            {"view 0.5 × text 0.6 × "}
            <Text style={{ opacity: 0.5, fontWeight: "bold" }}>span 0.5</Text>
          </Text>
        </View>
      </View>
    </Card>
  );
}

function TextSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card
      number={6}
      title="Text: runs, sizes, wrapping, alignment"
      accent={accents.text}
    >
      <Text style={styles.body}>
        {"Plain, "}
        <Text style={{ color: "#e03131" }}>red</Text>
        {", "}
        <Text style={{ fontWeight: "medium", color: "#2f9e44" }}>
          medium green
        </Text>
        {", "}
        <Text
          style={{
            fontWeight: "bold",
            color: styles === darkStyles ? lifted("#1971c2") : "#1971c2",
          }}
        >
          {"bold blue with a "}
          <Text style={{ color: "#f08c00" }}>nested orange</Text>
          {" run"}
        </Text>
        .
      </Text>
      <View style={styles.row}>
        <Text style={{ fontSize: 10 }}>10pt</Text>
        <Text style={{ fontSize: 14 }}>14pt</Text>
        <Text style={{ fontSize: 20 }}>20pt</Text>
        <Text style={{ fontSize: 28, fontWeight: "bold" }}>28pt</Text>
      </View>
      {(["start", "center", "end"] as const).map((textAlign) => (
        <Text
          key={textAlign}
          style={{
            textAlign,
            fontSize: 12,
            lineHeight: textAlign === "center" ? 22 : 16,
            padding: 4,
            backgroundColor: "#e3fafc",
            color: "#0b7285",
          }}
        >
          {`${textAlign}-aligned paragraph that wraps across lines inside its card, line height ${textAlign === "center" ? 22 : 16}pt.`}
        </Text>
      ))}
      <Text style={styles.note}>{"Explicit\nline breaks\nstay put."}</Text>
    </Card>
  );
}

function PressSection(): ReactNode {
  const styles = useStyles();
  const violet = styles === darkStyles ? lifted("#5f3dc4") : "#5f3dc4";
  const pink = styles === darkStyles ? lifted("#c2255c") : "#c2255c";
  const [pressed, setPressed] = useState("nothing yet");
  const [count, setCount] = useState(0);
  const press = (target: string) => () => {
    setPressed(target);
    setCount((value) => value + 1);
  };
  return (
    <Card number={7} title="Press targets" accent={accents.press}>
      <View style={styles.row}>
        <Button label="View button" onPress={press("view button")} />
        <View
          style={{ padding: 6, backgroundColor: "#e5dbff", borderRadius: 6 }}
          onPress={press("outer view")}
        >
          <View
            style={{ padding: 4, backgroundColor: "#b197fc", borderRadius: 4 }}
            onPress={press("inner view")}
          >
            <Text style={{ fontSize: 11, color: "#ffffff" }}>inner wins</Text>
          </View>
        </View>
      </View>
      <Text style={{ fontSize: 13 }} onPress={press("paragraph")}>
        {"Paragraph with "}
        <Text
          style={{ color: violet, fontWeight: "bold" }}
          onPress={press("first link")}
        >
          first link
        </Text>
        {" and "}
        <Text
          style={{ color: pink, fontWeight: "bold" }}
          onPress={press("second link")}
        >
          second link
        </Text>
        {"; elsewhere the paragraph itself."}
      </Text>
      <Text style={{ fontSize: 13, textAlign: "center" }}>
        {"Centred: "}
        <Text
          style={[styles.link, { color: violet }]}
          onPress={press("centred link")}
        >
          centred link
        </Text>
        {" and "}
        <Text
          style={[styles.link, { color: pink }]}
          onPress={press("centred second")}
        >
          another
        </Text>
      </Text>
      <Text style={{ fontSize: 13, textAlign: "end" }}>
        {"End-aligned: "}
        <Text
          style={[styles.link, { color: violet }]}
          onPress={press("end link")}
        >
          end link
        </Text>
      </Text>
      <Text style={styles.caption}>{`last press: ${pressed} (${count})`}</Text>
    </Card>
  );
}

function HiddenSection(): ReactNode {
  const styles = useStyles();
  const [boxHidden, setBoxHidden] = useState(false);
  const [spanHidden, setSpanHidden] = useState(false);
  return (
    <Card number={8} title="Hidden toggling" accent={accents.hidden}>
      <View style={styles.row}>
        <Button
          label={boxHidden ? "Show box" : "Hide box"}
          onPress={() => setBoxHidden((value) => !value)}
        />
        <Button
          label={spanHidden ? "Show span" : "Hide span"}
          onPress={() => setSpanHidden((value) => !value)}
        />
      </View>
      <View style={[styles.row, { backgroundColor: "#fff9db", padding: 4 }]}>
        <View style={{ width: 30, height: 30, backgroundColor: "#ffd43b" }} />
        <View
          hidden={boxHidden}
          style={{ width: 30, height: 30, backgroundColor: accents.hidden }}
        />
        <View style={{ width: 30, height: 30, backgroundColor: "#fab005" }} />
      </View>
      <Text style={styles.caption}>
        The middle box takes no space when hidden.
      </Text>
      <Text style={{ fontSize: 13 }}>
        {"Before "}
        <Text
          hidden={spanHidden}
          style={{ color: accents.hidden, fontWeight: "bold" }}
        >
          [hideable span]
        </Text>
        {" after."}
      </Text>
    </Card>
  );
}

// Every row stays mounted (about 8 KB of heap each), so the count is only as large
// as the card needs: far more rows than its viewport while keeping the gallery's
// heap headroom. Cards 13 and 23 show 100,000 windowed rows.
const LIST_ROWS = 1_000;

const listRowBase = {
  flexDirection: "row",
  justifyContent: "space-between",
  gap: 8,
  paddingHorizontal: 6,
  paddingVertical: 2,
} as const;

// Every eager row is retained, so each takes whole registered styles: one shared
// normalised style per kind instead of a merged copy per row (about 1.7 KB a row).
const listStyles = StyleSheet.create({
  evenRow: { ...listRowBase, backgroundColor: "#f8f9fa" },
  oddRow: { ...listRowBase, backgroundColor: "#e9ecef" },
  // A text's automatic minimum width is its unwrapped line, so a label in a row
  // overflows instead of wrapping unless that floor is removed.
  label: { fontSize: 11, color: "#2b2a26", flexShrink: 1, minWidth: 0 },
  number: { fontSize: 11, color: "#868e96", flexShrink: 0 },
});

/** A plain element, not a component: a component would add a fiber to every row. */
function listRow(index: number, label: string): ReactNode {
  return (
    <View
      key={index}
      style={index % 2 === 0 ? listStyles.evenRow : listStyles.oddRow}
    >
      <Text style={listStyles.label}>{label}</Text>
      <Text style={listStyles.number}>{`#${(index * 7919) % 10007}`}</Text>
    </View>
  );
}

// Only row 0 changes, so the other rows are built once. Hiding the list or editing
// row 0 then re-renders the card but stops at this element, instead of re-rendering
// every row and keeping a second fiber for each of its nodes (about 5.7 MB).
const unchangingListRows = (
  <>
    {Array.from({ length: LIST_ROWS - 1 }, (_, offset) =>
      listRow(offset + 1, `Row ${offset + 1}`),
    )}
  </>
);

function ListSection(): ReactNode {
  const styles = useStyles();
  const [shown, setShown] = useState(true);
  const [edits, setEdits] = useState(0);
  // Row 0 changes only on an edit: an appearance flip re-renders the card for its
  // sheet but builds no row.
  const firstRow = useMemo(
    () =>
      listRow(
        0,
        edits > 0
          ? `Row 0, edited ${edits} time${edits === 1 ? "" : "s"}, now long enough to wrap onto another line and push every row below it down`
          : "Row 0",
      ),
    [edits],
  );
  return (
    <Card
      number={9}
      title={`Large list: ${LIST_ROWS} rows`}
      accent={accents.list}
    >
      <View style={styles.row}>
        <Button
          label={shown ? "Hide list" : "Show list"}
          onPress={() => setShown((value) => !value)}
        />
        <Button
          label="Edit row 0"
          onPress={() => setEdits((value) => value + 1)}
        />
      </View>
      <Text style={styles.caption}>
        Scrolls natively; only rows in view are painted. Hiding keeps the scroll
        position.
      </Text>
      <View hidden={!shown}>
        <ScrollView
          style={{ height: 220, borderWidth: 1, borderColor: "#adb5bd" }}
        >
          {firstRow}
          {unchangingListRows}
        </ScrollView>
      </View>
    </Card>
  );
}

const tiles = [
  "#c3fae8",
  "#96f2d7",
  "#63e6be",
  "#38d9a9",
  "#20c997",
  "#12b886",
  "#0ca678",
  "#099268",
  "#087f5b",
  "#0b7285",
  "#1864ab",
  "#364fc7",
];

function ScrollSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card
      number={10}
      title="Nested scrolling, clipping"
      accent={accents.scroll}
    >
      <ScrollView
        style={{ height: 170, borderWidth: 1, borderColor: "#96f2d7" }}
        contentContainerStyle={{ padding: 6, gap: 6 }}
      >
        <Text style={styles.caption}>
          Vertical outer view; the strip below scrolls sideways and hands
          vertical motion to the outer view.
        </Text>
        <ScrollView
          horizontal
          style={{ height: 56, backgroundColor: "#f1f3f5", borderRadius: 4 }}
          contentContainerStyle={{ padding: 4, gap: 4 }}
        >
          {tiles.map((colour, index) => (
            <View
              key={colour}
              style={{
                width: 64,
                height: 48,
                borderRadius: 4,
                backgroundColor: colour,
                justifyContent: "center",
                alignItems: "center",
              }}
            >
              <Text style={{ fontSize: 11, color: "#ffffff" }}>
                {`tile ${index + 1}`}
              </Text>
            </View>
          ))}
        </ScrollView>
        {Array.from({ length: 8 }, (_, index) => (
          <View
            // biome-ignore lint/suspicious/noArrayIndexKey: rows are a fixed numbered sequence.
            key={index}
            style={{ padding: 6, backgroundColor: "#e6fcf5", borderRadius: 4 }}
          >
            <Text style={lightStyles.listText}>{`Outer row ${index + 1}`}</Text>
          </View>
        ))}
      </ScrollView>
      <View style={[styles.row, { gap: 12 }]}>
        <View
          style={{
            width: 96,
            height: 64,
            overflow: "hidden",
            borderRadius: 12,
            borderWidth: 2,
            borderColor: accents.scroll,
            backgroundColor: "#e6fcf5",
          }}
        >
          {[0, 1, 2, 3].map((stripe) => (
            <View
              key={stripe}
              style={{
                width: 160,
                height: 24,
                flexShrink: 0,
                marginLeft: -20 + stripe * 12,
                backgroundColor: tiles[stripe * 3] ?? accents.scroll,
              }}
            />
          ))}
        </View>
        <Text style={[styles.caption, { flexShrink: 1, minWidth: 0 }]}>
          overflow: hidden clips the stripes to the padding box. Clipping is
          rectangular: rounded corners do not clip yet.
        </Text>
      </View>
    </Card>
  );
}

const HOVER_ROWS = 200;

// The rows hold no state, so they are built once: a press elsewhere in the card
// re-renders the card but bails out at this element instead of re-rendering (and
// keeping a second fiber for) every row.
const hoverRows = (
  <ScrollView
    style={{ height: 140, borderWidth: 1, borderColor: accents.hover }}
  >
    {Array.from({ length: HOVER_ROWS }, (_, index) => (
      <View
        // biome-ignore lint/suspicious/noArrayIndexKey: rows are a fixed numbered sequence.
        key={index}
        style={lightStyles.hoverRow}
        hoverStyle={lightStyles.hoverRowHover}
      >
        <Text style={lightStyles.listText}>{`Hoverable row ${index}`}</Text>
      </View>
    ))}
  </ScrollView>
);

/** Busy-waits on the JS thread only; the window must stay live meanwhile. */
function blockJs(milliseconds: number): void {
  const end = performance.now() + milliseconds;
  while (performance.now() < end) {
    /* Deliberately occupy only the JS thread. */
  }
}

function HoverSection(): ReactNode {
  const styles = useStyles();
  const [presses, setPresses] = useState(0);
  const [stalls, setStalls] = useState(0);
  const [link, setLink] = useState("none yet");
  return (
    <Card number={11} title="Hover, press, cursor" accent={accents.hover}>
      <Text style={styles.caption}>
        Hover and pressed styles and the cursor are native: they keep working
        while JS is blocked. Block JS, then scroll and hover the list below.
      </Text>
      <View style={styles.row}>
        <Pressable
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
          pressedStyle={styles.pressablePressed}
          onPress={() => setPresses((value) => value + 1)}
        >
          <Text style={styles.buttonLabel}>Pressable</Text>
        </Pressable>
        <Pressable
          style={[styles.pressable, styles.stall]}
          hoverStyle={styles.stallHover}
          pressedStyle={styles.stallPressed}
          onPress={() => {
            blockJs(500);
            setStalls((value) => value + 1);
          }}
        >
          <Text style={styles.buttonLabel}>Block JS for 500 ms</Text>
        </Pressable>
      </View>
      <Text style={styles.caption}>
        {`presses ${presses} · stalls ${stalls} · last link: ${link}`}
      </Text>
      <Text style={{ fontSize: 13 }}>
        {"Links take a hover colour and the pointer: "}
        <Text
          style={styles.hoverLink}
          hoverStyle={styles.hoverLinkHover}
          onPress={() => setLink("first")}
        >
          first link
        </Text>
        {", "}
        <Text
          style={styles.hoverLink}
          hoverStyle={styles.hoverLinkHover}
          onPress={() => setLink("second")}
        >
          second link
        </Text>
        {"; selectable-looking text shows the "}
        <Text style={{ cursor: "text", fontWeight: "medium" }}>I-beam</Text>.
      </Text>
      <View style={styles.grow} hoverStyle={styles.growHover}>
        <Text style={lightStyles.listText}>
          Hover grows this box's vertical padding: a layout overlay.
        </Text>
      </View>
      {hoverRows}
    </Card>
  );
}

function FocusSection(): ReactNode {
  const styles = useStyles();
  const [focus, setFocus] = useState("none");
  const [blur, setBlur] = useState("none");
  const [lastKey, setLastKey] = useState("key: none");
  const [press, setPress] = useState({ count: 0, source: "none" });
  const target = (label: string) => (
    <Pressable
      key={label}
      style={{
        height: 32,
        flexShrink: 0,
        borderWidth: 2,
        borderColor: "#ffffff",
        padding: 4,
      }}
      focusStyle={{ borderColor: accents.focus }}
      hoverStyle={{ backgroundColor: "#fff0e6" }}
      pressedStyle={{ backgroundColor: "#f5c5a6" }}
      onFocus={() => setFocus(label)}
      onBlur={() => setBlur(label)}
      onPress={() =>
        setPress((previous) => ({ count: previous.count + 1, source: label }))
      }
      onKeyDown={(event) =>
        setLastKey(
          `key_down ${event.key} [${Object.entries(event.modifiers)
            .filter(([, enabled]) => enabled)
            .map(([modifier]) => modifier)
            .join(" ")}]`,
        )
      }
      onKeyUp={(event) =>
        setLastKey(
          `key_up ${event.key} [${Object.entries(event.modifiers)
            .filter(([, enabled]) => enabled)
            .map(([modifier]) => modifier)
            .join(" ")}]`,
        )
      }
    >
      <Text style={styles.listText}>{label}</Text>
    </Pressable>
  );
  return (
    <Card number={12} title="Focus and keyboard" accent={accents.focus}>
      <Text style={styles.caption}>{`focus: ${focus} · blur: ${blur}`}</Text>
      <Text style={styles.caption}>{lastKey}</Text>
      <Text style={styles.caption}>
        {`presses ${press.count} · last: ${press.source}`}
      </Text>
      <View style={{ flexDirection: "row", gap: 4 }}>
        {[1, 2, 3].map((number) => target(`button ${number}`))}
      </View>
      <ScrollView style={{ height: 100 }}>
        {Array.from({ length: 12 }, (_, index) => target(`row ${index + 1}`))}
      </ScrollView>
    </Card>
  );
}

function ControlsSection(): ReactNode {
  const styles = useStyles();
  const [remember, setRemember] = useState<boolean | "mixed">("mixed");
  const [wifi, setWifi] = useState(false);
  const [volume, setVolume] = useState(50);
  return (
    <Card number={14} title="Checkbox and Switch" accent={accents.controls}>
      <Text style={styles.caption}>
        Built from Pressable and Views; the state is app state. Space or Enter
        toggles a focused control. The Switch thumb jumps: no motion yet.
      </Text>
      <Checkbox value={remember} onValueChange={setRemember}>
        <Text style={{ fontSize: 13 }}>Remember me (starts mixed)</Text>
      </Checkbox>
      <Switch value={wifi} onValueChange={setWifi}>
        <Text style={{ fontSize: 13 }}>{`Wi-Fi ${wifi ? "on" : "off"}`}</Text>
      </Switch>
      <Text style={styles.caption}>{`Controlled Slider: ${volume}`}</Text>
      <Slider
        value={volume}
        maximumValue={100}
        step={1}
        onValueChange={setVolume}
        accessibilityLabel="Volume"
        minimumTrackTintColor="#2563eb"
        style={{ width: 220 }}
      />
    </Card>
  );
}

function ActivitySection(): ReactNode {
  const styles = useStyles();
  const [animating, setAnimating] = useState(true);
  return (
    <Card number={15} title="ActivityIndicator" accent={accents.controls}>
      <Text style={styles.caption}>
        Native arcs keep rotating while JS is busy. Stopping keeps their boxes;
        reduce motion freezes the arcs.
      </Text>
      <View style={[styles.row, { alignItems: "center", height: 40 }]}>
        <ActivityIndicator
          animating={animating}
          accessibilityLabel="Loading small"
        />
        <ActivityIndicator
          size="large"
          animating={animating}
          accessibilityLabel="Loading large"
        />
        <ActivityIndicator
          size={28}
          color="#e8590c"
          animating={animating}
          accessibilityLabel="Loading orange"
        />
      </View>
      <Pressable
        style={styles.pressable}
        onPress={() => setAnimating((running) => !running)}
      >
        <Text style={styles.buttonLabel}>
          {animating ? "Stop indicators" : "Start indicators"}
        </Text>
      </Pressable>
    </Card>
  );
}

/** Fractions the ProgressBar card steps through; 1.0000001 shows the clamp at full. */
const progressSteps = [0, 0.4, 1.0000001] as const;

function ProgressSection(): ReactNode {
  const styles = useStyles();
  const [step, setStep] = useState(1);
  const value = progressSteps[step % progressSteps.length] ?? 0;
  return (
    <Card number={20} title="ProgressBar" accent={accents.controls}>
      <Text style={styles.caption}>
        Two Views: the track is one progressbar semantic with a numeric value
        from 0 to 1; the hidden fill snaps to the new width.
      </Text>
      <ProgressBar value={value} accessibilityLabel="Download progress" />
      <ProgressBar
        value={1 - value}
        color="#e8590c"
        trackColor="#ffe8cc"
        style={{ width: 240, height: 6 }}
        accessibilityLabel="Remaining progress"
      />
      <Pressable
        style={styles.pressable}
        accessibilityLabel="Advance progress"
        onPress={() => setStep((current) => current + 1)}
      >
        <Text style={styles.buttonLabel}>{`Advance (${Math.round(
          Math.min(value, 1) * 100,
        )}%)`}</Text>
      </Pressable>
    </Card>
  );
}

const notesSeed = [
  "Notes wrap at the field's width and keep their line breaks. Up and Down move by the rows you see and remember the column across a short line; Option+Up and Option+Down jump between paragraphs.",
  "The field starts three lines tall, grows with its text up to eight lines and then scrolls inside. Page Up and Page Down move the caret by a screenful less one row.",
  "Cmd+Backspace deletes back to the start of the visual row. Enter adds a line here; Cmd+Enter would submit.",
].join("\n");

/** Lines the notes field keeps when its text is shorter. */
const NOTES_MIN_LINES = 3;

/** Messages the composer list keeps; older ones are counted, not shown. */
const SHOWN_MESSAGES = 4;

function MultilineSection(): ReactNode {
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
        {`${paragraphs} paragraphs · ${notes.length} characters`}
      </Text>
      <Text style={styles.caption}>
        Chat: Enter sends, Shift+Enter adds a line, at most 4 lines.
      </Text>
      <View style={styles.messages}>
        {hidden > 0 && (
          <Text style={styles.caption}>{`${hidden} earlier messages`}</Text>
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
    </Card>
  );
}

// Cards 13, 23 and 34 share one stable 100,000-number source: each copy cost about
// 2.2 MB of heap, and windowed lists only render the rows native asks for.
const hundredThousandRows = Array.from(
  { length: 100_000 },
  (_, index) => index,
);

function NativeListSection(): ReactNode {
  const styles = useStyles();
  const [lastPressed, setLastPressed] = useState("none");
  return (
    <Card
      number={13}
      title="List: 100,000 rows (windowed)"
      accent={accents.focus}
    >
      <Text style={styles.caption}>{`Last pressed row: ${lastPressed}`}</Text>
      <List
        data={hundredThousandRows}
        windowed
        itemExtent={48}
        keyExtractor={(item) => String(item)}
        style={{ height: 240 }}
        renderItem={({ item }) => (
          <Pressable
            onPress={() => setLastPressed(String(item + 1))}
            style={{
              height: 48,
              paddingHorizontal: 6,
              justifyContent: "center",
            }}
            hoverStyle={{ backgroundColor: "#e7f5ff" }}
            focusStyle={{ borderWidth: 2, borderColor: "#4263eb" }}
          >
            <Text style={{ fontSize: 13 }}>{`Row ${item + 1}`}</Text>
            <Text style={styles.caption}>Native fixed-extent windowing</Text>
          </Pressable>
        )}
      />
    </Card>
  );
}

const SECTION_COUNT = 200;
const ITEMS_PER_SECTION = 50;

/** Main-axis sizes of the card's rows; headers are clearly taller than items. */
const SECTION_ITEM_EXTENT = 30;
const SECTION_HEADER_EXTENT = 48;
const SECTION_FOOTER_EXTENT = 22;
const SECTION_SEPARATOR_EXTENT = 1;

/** Horizontal widths, so every kind of row is still told apart on screen. */
const SECTION_ITEM_WIDTH = 112;
const SECTION_HEADER_WIDTH = 168;
const SECTION_FOOTER_WIDTH = 84;

/** Long enough to start scrolling or Tab by hand after pressing the button. */
const LONG_STALL_MS = 4_000;

/** The one header that holds a text field, so typing while it is pinned is testable. */
const FILTER_SECTION = 2;

// Item keys only need to be unique within a section, so every section shares one array
// and 10,000 logical items cost 50 numbers of heap.
const sectionItems = Array.from(
  { length: ITEMS_PER_SECTION },
  (_, index) => index,
);
const sections: readonly Section<number>[] = Array.from(
  { length: SECTION_COUNT },
  (_, index) => ({ key: String(index + 1), data: sectionItems }),
);

function sectionKey(item: number): string {
  return String(item);
}

function SectionItemSeparator(): ReactNode {
  return (
    <View
      style={{ height: SECTION_SEPARATOR_EXTENT, backgroundColor: "#dee2e6" }}
    />
  );
}

/** A horizontal list's row wrapper is a row, so its separator is a vertical line. */
function SectionColumnSeparator(): ReactNode {
  return (
    <View
      style={{ width: SECTION_SEPARATOR_EXTENT, backgroundColor: "#dee2e6" }}
    />
  );
}

/** Press counters survive rows leaving the mounted window. */
type PressCounts = ReadonlyMap<string, number>;

function SectionHeader(props: {
  number: number;
  transparent: boolean;
  horizontal: boolean;
  marks: number;
  onMark: () => void;
  filter: string;
  onFilter: (text: string) => void;
}): ReactNode {
  const styles = useStyles();
  return (
    <View
      style={[
        props.horizontal
          ? { width: SECTION_HEADER_WIDTH, flexGrow: 1 }
          : { height: SECTION_HEADER_EXTENT, flexDirection: "row" },
        {
          gap: 6,
          paddingHorizontal: 8,
          paddingVertical: 4,
          alignItems: props.horizontal ? "stretch" : "center",
          justifyContent: props.horizontal ? "center" : "flex-start",
          // 25% alpha lets rows scrolling under a pinned header show through.
          backgroundColor: props.transparent ? "#4c6ef540" : "#dbe4ff",
          borderWidth: 1,
          borderColor: "#4c6ef5",
        },
      ]}
    >
      <Text style={{ fontSize: 13, fontWeight: "bold", color: "#364fc7" }}>
        {`Section ${props.number}`}
      </Text>
      <Pressable
        style={[styles.sectionButton, styles.sectionFocusable]}
        hoverStyle={styles.pressableHover}
        pressedStyle={styles.pressablePressed}
        focusStyle={styles.sectionFocus}
        onPress={props.onMark}
        accessibilityLabel={`Mark section ${props.number}`}
      >
        <Text style={styles.buttonLabel}>{`Mark (${props.marks})`}</Text>
      </Pressable>
      {props.number === FILTER_SECTION && (
        <TextInput
          value={props.filter}
          onChangeText={props.onFilter}
          placeholder="filter"
          accessibilityLabel={`Filter section ${props.number}`}
          style={styles.sectionFilter}
          focusStyle={styles.fieldFocus}
        />
      )}
    </View>
  );
}

function SectionListSection(): ReactNode {
  const styles = useStyles();
  const [transparent, setTransparent] = useState(false);
  const [horizontal, setHorizontal] = useState(false);
  const [sticky, setSticky] = useState(true);
  const [presses, setPresses] = useState<PressCounts>(new Map());
  const [lastPressed, setLastPressed] = useState("none");
  const [filter, setFilter] = useState("");
  const [stalls, setStalls] = useState(0);
  const count = (key: string) => presses.get(key) ?? 0;
  const press = (key: string, label: string) => {
    setPresses((previous) =>
      new Map(previous).set(key, (previous.get(key) ?? 0) + 1),
    );
    setLastPressed(label);
  };
  const stall = (milliseconds: number) => {
    blockJs(milliseconds);
    setStalls((value) => value + 1);
  };
  return (
    <Card
      number={17}
      title={`SectionList: ${SECTION_COUNT * ITEMS_PER_SECTION} items in ${SECTION_COUNT} sections (windowed)`}
      accent={accents.sections}
    >
      <Text style={styles.caption}>
        Estimated extents, sticky headers on by default. Rows and header buttons
        count their presses; Section 2's header has a text field. Card 23 shows
        jumping to a section from code.
      </Text>
      <View style={{ gap: 2 }}>
        <Switch value={transparent} onValueChange={setTransparent}>
          <Text style={{ fontSize: 12 }}>Transparent headers</Text>
        </Switch>
        <Switch value={horizontal} onValueChange={setHorizontal}>
          <Text style={{ fontSize: 12 }}>Horizontal</Text>
        </Switch>
        <Switch value={sticky} onValueChange={setSticky}>
          <Text style={{ fontSize: 12 }}>Sticky headers</Text>
        </Switch>
      </View>
      <View style={styles.row}>
        <Pressable
          style={[styles.pressable, styles.stall]}
          hoverStyle={styles.stallHover}
          pressedStyle={styles.stallPressed}
          onPress={() => stall(500)}
        >
          <Text style={styles.buttonLabel}>Block JS for 500 ms</Text>
        </Pressable>
        <Pressable
          style={[styles.pressable, styles.stall]}
          hoverStyle={styles.stallHover}
          pressedStyle={styles.stallPressed}
          onPress={() => stall(LONG_STALL_MS)}
        >
          <Text style={styles.buttonLabel}>Block JS for 4 s</Text>
        </Pressable>
      </View>
      <Text style={styles.caption}>
        {`last pressed: ${lastPressed} · stalls ${stalls} · filter: "${filter}"`}
      </Text>
      <SectionList
        sections={sections}
        windowed
        horizontal={horizontal}
        stickySectionHeadersEnabled={sticky}
        estimatedItemExtent={SECTION_ITEM_EXTENT}
        keyExtractor={sectionKey}
        style={{ height: 240, borderWidth: 1, borderColor: accents.sections }}
        renderSectionHeader={({ section }) => {
          const number = Number(section.key);
          return (
            <SectionHeader
              number={number}
              transparent={transparent}
              horizontal={horizontal}
              marks={count(`header ${number}`)}
              onMark={() =>
                press(`header ${number}`, `Section ${number} header`)
              }
              filter={filter}
              onFilter={setFilter}
            />
          );
        }}
        renderSectionFooter={({ section }) => (
          <View
            style={[
              horizontal
                ? { width: SECTION_FOOTER_WIDTH, justifyContent: "center" }
                : { height: SECTION_FOOTER_EXTENT, justifyContent: "center" },
              { paddingHorizontal: 8, backgroundColor: "#f1f3f5" },
            ]}
          >
            <Text
              style={styles.caption}
            >{`End of section ${section.key}`}</Text>
          </View>
        )}
        ItemSeparatorComponent={
          horizontal ? SectionColumnSeparator : SectionItemSeparator
        }
        renderItem={({ item, section }) => {
          const label = `Section ${section.key} item ${item + 1}`;
          const key = `${section.key}.${item}`;
          const pressed = count(key);
          return (
            <Pressable
              onPress={() => press(key, label)}
              accessibilityLabel={label}
              style={[
                horizontal
                  ? {
                      width: SECTION_ITEM_WIDTH,
                      flexGrow: 1,
                      justifyContent: "center",
                    }
                  : {
                      height: SECTION_ITEM_EXTENT,
                      flexDirection: "row",
                      justifyContent: "space-between",
                      alignItems: "center",
                    },
                styles.sectionFocusable,
                {
                  paddingHorizontal: 8,
                  backgroundColor: pressed > 0 ? "#fff3bf" : "#ffffff",
                },
              ]}
              hoverStyle={{ backgroundColor: "#e7f5ff" }}
              pressedStyle={{ backgroundColor: "#d0ebff" }}
              focusStyle={styles.sectionFocus}
            >
              <Text style={lightStyles.listText}>{`Item ${item + 1}`}</Text>
              <Text style={lightStyles.caption}>{`pressed ${pressed}`}</Text>
            </Pressable>
          );
        }}
      />
    </Card>
  );
}

/** Explicit labels let the headless gate find the same controls as the screen check. */
function MenuTrigger(props: { label: string; onOpen: () => void }): ReactNode {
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

function MenusSection(): ReactNode {
  const styles = useStyles();
  const [open, setOpen] = useState<string | null>(null);
  const [context, setContext] = useState({ x: 0, y: 0 });
  const [sidebar, setSidebar] = useState(true);
  const [density, setDensity] = useState("Comfortable");
  const [picker, setPicker] = useState<string | number>("blue");
  const [dialog, setDialog] = useState(false);
  const [lastAction, setLastAction] = useState("none");
  const [actions, setActions] = useState(0);
  const action = (label: string) => {
    setLastAction(label);
    setActions((count) => count + 1);
  };
  const close = () => setOpen(null);
  const closeDialog = () => {
    close();
    setDialog(false);
    action("Close menu dialog");
  };
  return (
    <Card number={18} title="Menus" accent={accents.focus}>
      <Text style={styles.caption}>
        Click or focus a trigger and press Enter, Space or Down. Menus close
        after a choice. Tab is ignored inside; arrows wrap; Escape returns
        focus.
      </Text>
      <View style={styles.row}>
        <Menu
          visible={open === "File"}
          anchor={<MenuTrigger label="File" onOpen={() => setOpen("File")} />}
          offset={4}
          onRequestClose={close}
          accessibilityLabel="File menu"
        >
          <Menu.Item title="New" onPress={() => action("New")} />
          <Menu.Item title="Open…" onPress={() => action("Open")} />
          <Menu.Separator />
          <Menu.Item title="Save" onPress={() => action("Save")} />
          <Menu.Item title="Save as…" onPress={() => action("Save as")} />
          <Menu.Item title="Export (unavailable)" disabled />
        </Menu>
        <Menu
          visible={open === "Edit"}
          anchor={<MenuTrigger label="Edit" onOpen={() => setOpen("Edit")} />}
          offset={4}
          onRequestClose={close}
          accessibilityLabel="Edit menu"
        >
          <Menu.Item title="Undo" onPress={() => action("Undo")} />
          <Menu.Item title="Redo" disabled />
          <Menu.Separator />
          <Menu.Item title="Cut" onPress={() => action("Cut")} />
          <Menu.Item title="Copy" onPress={() => action("Copy")} />
          <Menu.Item title="Paste" onPress={() => action("Paste")} />
        </Menu>
        <Menu
          visible={open === "View"}
          anchor={<MenuTrigger label="View" onOpen={() => setOpen("View")} />}
          offset={4}
          onRequestClose={close}
          accessibilityLabel="View menu"
        >
          <Menu.Item
            title="Show sidebar"
            checked={sidebar}
            onPress={() => {
              setSidebar(!sidebar);
              action(`Sidebar ${sidebar ? "off" : "on"}`);
            }}
          />
          <Menu.Separator />
          {["Comfortable", "Compact"].map((value) => (
            <Menu.Item
              key={value}
              title={value}
              role="menuitemradio"
              checked={density === value}
              onPress={() => {
                setDensity(value);
                action(`Density ${value}`);
              }}
            />
          ))}
        </Menu>
      </View>
      <Text
        style={styles.caption}
      >{`Sidebar: ${sidebar ? "on" : "off"} · Density: ${density}`}</Text>
      <View
        accessibilityLabel="Context menu area"
        onContextMenu={({ nativeEvent }) => {
          setContext({ x: nativeEvent.pageX, y: nativeEvent.pageY });
          setOpen("context");
          action("Context area opened");
        }}
        style={{
          height: 100,
          padding: 8,
          backgroundColor: "#edf2ff",
          borderWidth: 1,
          borderColor: "#91a7ff",
        }}
      >
        <Text style={lightStyles.caption}>
          Right-click or Control-click this area, including near its
          right/bottom edge.
        </Text>
        <Text style={pinnedInk}>
          Outer text ·{" "}
          <Text
            accessibilityLabel="Context menu text span"
            style={styles.hoverLink}
            onContextMenu={({ nativeEvent }) => {
              setContext({ x: nativeEvent.pageX, y: nativeEvent.pageY });
              setOpen("context");
              action("Text span opened");
            }}
          >
            context text span
          </Text>{" "}
          · outer text
        </Text>
      </View>
      <Menu
        visible={open === "context"}
        anchor={context}
        onRequestClose={close}
        accessibilityLabel="Pointer context menu"
      >
        <Menu.Item
          title="Inspect target"
          onPress={() => action("Inspect target")}
        />
        <Menu.Item
          title="Copy location"
          onPress={() =>
            action(
              `Copy location ${Math.round(context.x)}, ${Math.round(context.y)}`,
            )
          }
        />
        <Menu.Separator />
        <Menu.Item title="Unavailable action" disabled />
      </Menu>
      <View style={styles.row}>
        <Menu
          visible={open === "long"}
          anchor={
            <MenuTrigger label="64 commands" onOpen={() => setOpen("long")} />
          }
          offset={4}
          onRequestClose={close}
          accessibilityLabel="Long commands menu"
        >
          <ScrollView style={{ height: 240 }}>
            {open === "long" &&
              Array.from({ length: 64 }, (_, index) => {
                const title =
                  index === 0
                    ? "Apricot 01"
                    : index === 62
                      ? "Save"
                      : index === 63
                        ? "Save as"
                        : `Command ${String(index + 1).padStart(2, "0")}`;
                return (
                  <Menu.Item
                    key={title}
                    title={title}
                    onPress={() => action(title)}
                  />
                );
              })}
          </ScrollView>
        </Menu>
        <Picker
          accessibilityLabel="Menu companion colour"
          selectedValue={picker}
          onValueChange={(value) => {
            setPicker(value);
            action(`Colour ${value}`);
          }}
        >
          <Picker.Item label="Blue" value="blue" />
          <Picker.Item label="Green" value="green" />
          <Picker.Item label="Red (unavailable)" value="red" enabled={false} />
        </Picker>
      </View>
      <MenuTrigger
        label="Open menu dialog"
        onOpen={() => {
          setDialog(true);
          action("Open menu dialog");
        }}
      />
      {dialog && (
        <Modal
          transparent
          onRequestClose={closeDialog}
          accessibilityLabel="Menu test dialog"
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 320,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text>Menu inside a dialog</Text>
              <Menu
                visible={open === "dialog"}
                anchor={
                  <MenuTrigger
                    label="Dialog actions"
                    onOpen={() => setOpen("dialog")}
                  />
                }
                onRequestClose={close}
                offset={4}
                accessibilityLabel="Dialog actions menu"
              >
                <Menu.Item
                  title="Apply in dialog"
                  onPress={() => action("Apply in dialog")}
                />
                <Menu.Item
                  title="Keep editing"
                  onPress={() => action("Keep editing")}
                />
              </Menu>
              <Text
                style={styles.caption}
              >{`last action: ${lastAction} · ${actions}`}</Text>
              <MenuTrigger label="Close menu dialog" onOpen={closeDialog} />
            </View>
          </View>
        </Modal>
      )}
      <Text
        style={styles.caption}
      >{`last action: ${lastAction} · ${actions}`}</Text>
    </Card>
  );
}

// ISO 3166-1 territories (tzdb), plus Kosovo, for a repeatable 250-choice specimen.
const pickerCountries = [
  "Afghanistan",
  "Albania",
  "Algeria",
  "Andorra",
  "Angola",
  "Anguilla",
  "Antarctica",
  "Antigua & Barbuda",
  "Argentina",
  "Armenia",
  "Aruba",
  "Australia",
  "Austria",
  "Azerbaijan",
  "Bahamas",
  "Bahrain",
  "Bangladesh",
  "Barbados",
  "Belarus",
  "Belgium",
  "Belize",
  "Benin",
  "Bermuda",
  "Bhutan",
  "Bolivia",
  "Bosnia & Herzegovina",
  "Botswana",
  "Bouvet Island",
  "Brazil",
  "Britain (UK)",
  "British Indian Ocean Territory",
  "Brunei",
  "Bulgaria",
  "Burkina Faso",
  "Burundi",
  "Cambodia",
  "Cameroon",
  "Canada",
  "Cape Verde",
  "Caribbean NL",
  "Cayman Islands",
  "Central African Rep.",
  "Chad",
  "Chile",
  "China",
  "Christmas Island",
  "Cocos (Keeling) Islands",
  "Colombia",
  "Comoros",
  "Congo (Dem. Rep.)",
  "Congo (Rep.)",
  "Cook Islands",
  "Costa Rica",
  "Croatia",
  "Cuba",
  "Curaçao",
  "Cyprus",
  "Czech Republic",
  "Côte d’Ivoire",
  "Denmark",
  "Djibouti",
  "Dominica",
  "Dominican Republic",
  "East Timor",
  "Ecuador",
  "Egypt",
  "El Salvador",
  "Equatorial Guinea",
  "Eritrea",
  "Estonia",
  "Eswatini (Swaziland)",
  "Ethiopia",
  "Falkland Islands",
  "Faroe Islands",
  "Fiji",
  "Finland",
  "France",
  "French Guiana",
  "French Polynesia",
  "French S. Terr.",
  "Gabon",
  "Gambia",
  "Georgia",
  "Germany",
  "Ghana",
  "Gibraltar",
  "Greece",
  "Greenland",
  "Grenada",
  "Guadeloupe",
  "Guam",
  "Guatemala",
  "Guernsey",
  "Guinea",
  "Guinea-Bissau",
  "Guyana",
  "Haiti",
  "Heard Island & McDonald Islands",
  "Honduras",
  "Hong Kong",
  "Hungary",
  "Iceland",
  "India",
  "Indonesia",
  "Iran",
  "Iraq",
  "Ireland",
  "Isle of Man",
  "Israel",
  "Italy",
  "Jamaica",
  "Japan",
  "Jersey",
  "Jordan",
  "Kazakhstan",
  "Kenya",
  "Kiribati",
  "Korea (North)",
  "Korea (South)",
  "Kosovo",
  "Kuwait",
  "Kyrgyzstan",
  "Laos",
  "Latvia",
  "Lebanon",
  "Lesotho",
  "Liberia",
  "Libya",
  "Liechtenstein",
  "Lithuania",
  "Luxembourg",
  "Macau",
  "Madagascar",
  "Malawi",
  "Malaysia",
  "Maldives",
  "Mali",
  "Malta",
  "Marshall Islands",
  "Martinique",
  "Mauritania",
  "Mauritius",
  "Mayotte",
  "Mexico",
  "Micronesia",
  "Moldova",
  "Monaco",
  "Mongolia",
  "Montenegro",
  "Montserrat",
  "Morocco",
  "Mozambique",
  "Myanmar (Burma)",
  "Namibia",
  "Nauru",
  "Nepal",
  "Netherlands",
  "New Caledonia",
  "New Zealand",
  "Nicaragua",
  "Niger",
  "Nigeria",
  "Niue",
  "Norfolk Island",
  "North Macedonia",
  "Northern Mariana Islands",
  "Norway",
  "Oman",
  "Pakistan",
  "Palau",
  "Palestine",
  "Panama",
  "Papua New Guinea",
  "Paraguay",
  "Peru",
  "Philippines",
  "Pitcairn",
  "Poland",
  "Portugal",
  "Puerto Rico",
  "Qatar",
  "Romania",
  "Russia",
  "Rwanda",
  "Réunion",
  "Samoa (American)",
  "Samoa (western)",
  "San Marino",
  "Sao Tome & Principe",
  "Saudi Arabia",
  "Senegal",
  "Serbia",
  "Seychelles",
  "Sierra Leone",
  "Singapore",
  "Slovakia",
  "Slovenia",
  "Solomon Islands",
  "Somalia",
  "South Africa",
  "South Georgia & the South Sandwich Islands",
  "South Sudan",
  "Spain",
  "Sri Lanka",
  "St Barthelemy",
  "St Helena",
  "St Kitts & Nevis",
  "St Lucia",
  "St Maarten (Dutch)",
  "St Martin (French)",
  "St Pierre & Miquelon",
  "St Vincent",
  "Sudan",
  "Suriname",
  "Svalbard & Jan Mayen",
  "Sweden",
  "Switzerland",
  "Syria",
  "Taiwan",
  "Tajikistan",
  "Tanzania",
  "Thailand",
  "Togo",
  "Tokelau",
  "Tonga",
  "Trinidad & Tobago",
  "Tunisia",
  "Turkey",
  "Turkmenistan",
  "Turks & Caicos Is",
  "Tuvalu",
  "US minor outlying islands",
  "Uganda",
  "Ukraine",
  "United Arab Emirates",
  "United States",
  "Uruguay",
  "Uzbekistan",
  "Vanuatu",
  "Vatican City",
  "Venezuela",
  "Vietnam",
  "Virgin Islands (UK)",
  "Virgin Islands (US)",
  "Wallis & Futuna",
  "Western Sahara",
  "Yemen",
  "Zambia",
  "Zimbabwe",
  "Åland Islands",
];
const pickerListRows = ["First row", "Second row", "Third row"];

// Module-level items keep every Picker's children stable across renders, so a
// selection does not rebuild them (250 for the country picker) and each Picker
// sees the same children it parsed last time.
const sizeChoices = [
  <Picker.Item key="small" label="Small" value="Small" />,
  <Picker.Item key="medium" label="Medium" value="Medium" />,
  <Picker.Item key="large" label="Large" value="Large" enabled={false} />,
];
const countryChoices = pickerCountries.map((name) => (
  <Picker.Item key={name} label={name} value={name} />
));

function PickersSection(): ReactNode {
  const styles = useStyles();
  const [size, setSize] = useState<string | number>("Medium");
  const [placeholder, setPlaceholder] = useState<string | number>("");
  const [country, setCountry] = useState<string | number>("Japan");
  const [dialogValue, setDialogValue] = useState<string | number>("Medium");
  const [rowValue, setRowValue] = useState<string | number>("Medium");
  const [dialog, setDialog] = useState(false);
  return (
    <Card number={19} title="Pickers" accent={accents.focus}>
      <Text style={styles.caption}>
        Space, Enter, Up or Down opens; native arrows, Home/End and type-ahead
        navigate. Escape cancels.
      </Text>
      <Picker
        accessibilityLabel="Size"
        accessibilityHint="Sets the print size"
        selectedValue={size}
        onValueChange={setSize}
      >
        {sizeChoices}
      </Picker>
      <Text>{`selected: size ${size}`}</Text>
      <Picker
        accessibilityLabel="Disabled size"
        enabled={false}
        selectedValue="Medium"
      >
        {sizeChoices}
      </Picker>
      <Text>selected: disabled Medium</Text>
      <Picker
        accessibilityLabel="Optional size"
        placeholder="Choose a size"
        selectedValue={placeholder}
        onValueChange={setPlaceholder}
      >
        {sizeChoices}
      </Picker>
      <Text>{`selected: optional ${placeholder || "none"}`}</Text>
      <Picker
        accessibilityLabel="Country"
        selectedValue={country}
        onValueChange={setCountry}
      >
        {countryChoices}
      </Picker>
      <Text>{`selected: country ${country}`}</Text>
      <List
        data={pickerListRows}
        itemExtent={60}
        style={{ height: 120 }}
        keyExtractor={(item) => item}
        renderItem={({ item }) => (
          <View style={{ height: 60 }}>
            <Text>{item}</Text>
            <Picker
              accessibilityLabel={`List size ${item}`}
              selectedValue={rowValue}
              onValueChange={setRowValue}
            >
              {sizeChoices}
            </Picker>
          </View>
        )}
      />
      <Text>{`selected: list ${rowValue}`}</Text>
      <MenuTrigger label="Open picker dialog" onOpen={() => setDialog(true)} />
      <Text>{`selected: dialog ${dialogValue}`}</Text>
      {dialog && (
        <Modal
          transparent
          accessibilityLabel="Picker test dialog"
          onRequestClose={() => setDialog(false)}
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 320,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text>Picker inside a dialog</Text>
              <Picker
                accessibilityLabel="Dialog size"
                selectedValue={dialogValue}
                onValueChange={setDialogValue}
              >
                {sizeChoices}
              </Picker>
              <Text>{`selected: dialog ${dialogValue}`}</Text>
              <MenuTrigger
                label="Close picker dialog"
                onOpen={() => setDialog(false)}
              />
            </View>
          </View>
        </Modal>
      )}
    </Card>
  );
}

function MenuBarSection(): ReactNode {
  const styles = useStyles();
  const [toolbar, setToolbar] = useState(true);
  // As in NSDocument, the document is edited while it has unsaved changes; a
  // further change re-renders without changing any declaration.
  const [changeCount, setChangeCount] = useState(0);
  const [lastCommand, setLastCommand] = useState("none");
  const edited = changeCount > 0;
  useMenuBar({
    menus: [
      {
        label: "File",
        items: [
          {
            label: "New",
            shortcut: "cmd+shift+n",
            onSelect: () => setLastCommand("File › New"),
          },
          { label: "Open…", onSelect: () => setLastCommand("File › Open…") },
          { type: "separator" },
          {
            label: "Revert",
            disabled: true,
            onSelect: () => setLastCommand("File › Revert"),
          },
          {
            label: "Export",
            items: [
              {
                label: "As PDF",
                onSelect: () => setLastCommand("File › Export › As PDF"),
              },
              {
                label: "As PNG",
                onSelect: () => setLastCommand("File › Export › As PNG"),
              },
            ],
          },
        ],
      },
      "edit",
      {
        label: "View",
        items: [
          {
            label: "Show toolbar",
            checked: toolbar,
            onSelect: () => {
              setToolbar((shown) => !shown);
              setLastCommand("View › Show toolbar");
            },
          },
        ],
      },
      "window",
    ],
  });
  useWindowTitle(edited ? "Tansy gallery — Edited" : "Tansy gallery", {
    edited,
  });
  return (
    <Card number={24} title="Menu bar & title" accent={accents.focus}>
      <Text style={styles.caption}>
        This card owns the app menu bar (File, Edit, View, Window) and the
        window title. The View menu checkmark and the Switch share one state.
      </Text>
      <Switch value={toolbar} onValueChange={setToolbar}>
        <Text style={{ fontSize: 13 }}>Show toolbar</Text>
      </Switch>
      <View hidden={!toolbar} style={styles.track}>
        <Chips colour={accents.focus} count={4} />
      </View>
      <View style={styles.row}>
        <NativeButton
          title="Make a change"
          onPress={() => setChangeCount((count) => count + 1)}
        />
        <NativeButton title="Save" onPress={() => setChangeCount(0)} />
      </View>
      <Text>{`Last menu command: ${lastCommand}`}</Text>
    </Card>
  );
}

function AlertSection(): ReactNode {
  const [lastResult, setLastResult] = useState("No alert answered yet");
  const options = {
    onDismiss: () => setLastResult("Dismissed"),
    onError: (error: Error) => setLastResult(`Alert failed: ${error.message}`),
  };
  return (
    <Card number={21} title="Alert" accent={accents.controls}>
      <Button
        label="Info alert"
        onPress={() =>
          Alert.alert(
            "Information",
            "Your changes are saved.",
            [{ text: "OK", onPress: () => setLastResult("Info: OK") }],
            options,
          )
        }
      />
      <Button
        label="Warning alert"
        onPress={() =>
          Alert.alert(
            "Warning",
            "Continue with this action?",
            [
              {
                text: "Continue",
                onPress: () => setLastResult("Warning: Continue"),
              },
              {
                text: "Cancel",
                style: "cancel",
                onPress: () => setLastResult("Warning: Cancel"),
              },
            ],
            { ...options, level: "warning" },
          )
        }
      />
      <Button
        label="Three-button alert"
        onPress={() =>
          Alert.alert(
            "Save changes?",
            "Choose what to do with your draft.",
            [
              { text: "Save", onPress: () => setLastResult("Draft: Save") },
              {
                text: "Discard",
                onPress: () => setLastResult("Draft: Discard"),
              },
              {
                text: "Cancel",
                style: "cancel",
                onPress: () => setLastResult("Draft: Cancel"),
              },
            ],
            options,
          )
        }
      />
      <Text>{`Last result: ${lastResult}`}</Text>
    </Card>
  );
}

/** Taller than the gallery's 860 pt window, so the panel hits its margin cap. */
const TALL_CONTENT_HEIGHT = 1_200;

function RenameSheetBody(props: {
  draft: string;
  onDraftChange: (draft: string) => void;
  tall: boolean;
  onCancel: () => void;
  onDone: () => void;
}): ReactNode {
  const styles = useStyles();
  const [size, setSize] = useState<string | number>("Medium");
  const [alertResult, setAlertResult] = useState("none");
  // Sheet's default panel is #2b2b2b in Dark, so this content keeps its own inks
  // rather than the gallery's pinned black (./ink.tsx).
  const dark = useColorScheme() === "dark";
  const ink = { color: dark ? "#f1f3f5" : "#1d1b16" };
  const muted = [styles.caption, dark && { color: "#adb5bd" }];
  return (
    <>
      <Text style={[{ fontSize: 15, fontWeight: "bold" }, ink]}>
        Rename document
      </Text>
      <Text style={muted}>
        Return in the field or Done renames; Cancel, Escape or Cmd+. keep the
        old name.
      </Text>
      {/* The first focusable node in the sheet, so modal initial focus lands here. */}
      <TextInput
        value={props.draft}
        onChangeText={props.onDraftChange}
        onSubmit={props.onDone}
        accessibilityLabel="Document name"
        style={styles.field}
        focusStyle={styles.fieldFocus}
      />
      <Picker
        accessibilityLabel="Sheet size"
        selectedValue={size}
        onValueChange={setSize}
      >
        {sizeChoices}
      </Picker>
      <NativeButton
        title="Show alert…"
        onPress={() =>
          Alert.alert(
            "Alert over a sheet",
            "The sheet stays open underneath.",
            [{ text: "OK", onPress: () => setAlertResult("OK") }],
            {
              onError: (error: Error) =>
                setAlertResult(`failed: ${error.message}`),
            },
          )
        }
      />
      <Text style={muted}>{`Alert: ${alertResult}`}</Text>
      {props.tall && (
        // The viewport shrinks; its child must keep its height to exercise scrolling.
        <ScrollView style={{ flexShrink: 1 }}>
          <View
            style={{
              height: TALL_CONTENT_HEIGHT,
              flexShrink: 0,
              justifyContent: "space-between",
              padding: 6,
              borderWidth: 1,
              borderColor: accents.controls,
              borderRadius: 6,
            }}
          >
            <Text style={muted}>Top of 1,200 pt content</Text>
            <Text style={muted}>Bottom of 1,200 pt content</Text>
          </View>
        </ScrollView>
      )}
      <View style={[styles.row, { justifyContent: "flex-end" }]}>
        <NativeButton title="Cancel" color="#868e96" onPress={props.onCancel} />
        <NativeButton title="Done" onPress={props.onDone} />
      </View>
    </>
  );
}

function SheetSection(): ReactNode {
  const styles = useStyles();
  const [open, setOpen] = useState(false);
  const [tall, setTall] = useState(false);
  const [name, setName] = useState("Untitled");
  const [draft, setDraft] = useState(name);
  const [reason, setReason] = useState("none");
  const [dismissed, setDismissed] = useState(false);
  const close = (why: string) => {
    setOpen(false);
    setReason(why);
  };
  return (
    <Card number={38} title="Sheet" accent={accents.controls}>
      <Text style={styles.caption}>
        A Tansy sheet beside card 21's native alert sheet. Tab wraps inside it;
        the Picker and the alert open over it, and Cmd+W stays withdrawn.
      </Text>
      <Checkbox value={tall} onValueChange={setTall}>
        <Text style={{ fontSize: 13 }}>Tall content</Text>
      </Checkbox>
      <NativeButton
        title="Show sheet"
        onPress={() => {
          setDraft(name);
          setDismissed(false);
          setOpen(true);
        }}
      />
      <Text style={styles.caption}>
        {`Name: ${name} · Last close: ${reason}${dismissed ? " · dismissed" : ""}`}
      </Text>
      {/* Sheet mounts its layer only while open and until native reports dismissal. */}
      <Sheet
        visible={open}
        accessibilityLabel="Rename document"
        onRequestClose={() => close("Escape or Cmd+.")}
        onDismiss={() => setDismissed(true)}
        style={{ width: 360, gap: 10 }}
      >
        <RenameSheetBody
          draft={draft}
          onDraftChange={setDraft}
          tall={tall}
          onCancel={() => close("Cancel")}
          onDone={() => {
            setName(draft);
            close("Done");
          }}
        />
      </Sheet>
    </Card>
  );
}

function ButtonSection(): ReactNode {
  const styles = useStyles();
  const [presses, setPresses] = useState(0);
  return (
    <Card number={22} title="Button" accent={accents.controls}>
      <Text style={styles.caption}>
        Tab to focus; Enter or Space activates. Hover and press stay native.
      </Text>
      <NativeButton
        title="Press button"
        onPress={() => setPresses(presses + 1)}
        tooltip="Try pointer or keyboard activation"
        accessibilityHint="Increments the count"
      />
      <NativeButton
        title="Custom accent"
        color="#7057c8"
        onPress={() => setPresses(presses + 1)}
      />
      <NativeButton
        title="Disabled button"
        disabled
        onPress={() => setPresses(presses + 1)}
      />
      <Text>{`Button presses: ${presses}`}</Text>
    </Card>
  );
}

const scrollSectionItems = Array.from({ length: 12 }, (_, index) => index);
const scrollSections: readonly Section<number>[] = ["One", "Two", "Three"].map(
  (key) => ({ key, data: scrollSectionItems }),
);
const initialMessages = Array.from(
  { length: 12 },
  (_, index) =>
    `Message ${index + 1}${index % 3 === 0 ? " — a longer message with extra room to demonstrate measured rows." : ""}`,
);

function ListScrollingSection(): ReactNode {
  const styles = useStyles();
  const list = useRef<ListHandle>(null);
  const chat = useRef<ListHandle>(null);
  const sectionList = useRef<SectionListHandle>(null);
  const [lastAction, setLastAction] = useState("Ready");
  const [messages, setMessages] = useState(initialMessages);
  return (
    <Card number={23} title="List scrolling" accent={accents.scroll}>
      <Text style={styles.caption}>
        100,000 windowed rows. Jumps keep focus on the button; unmounted rows
        show native placeholders until JS supplies them.
      </Text>
      <NativeButton
        title="Top"
        onPress={() => {
          list.current?.scrollToIndex({ index: 0 });
          setLastAction("Top");
        }}
      />
      <NativeButton
        title="Row 50,000 centred"
        onPress={() => {
          list.current?.scrollToIndex({ index: 50_000, viewPosition: 0.5 });
          setLastAction("Row 50,000 centred");
        }}
      />
      <View style={styles.row}>
        <NativeButton
          title="End"
          onPress={() => {
            list.current?.scrollToEnd();
            setLastAction("End");
          }}
        />
        <NativeButton
          title="Offset 1,000 pt"
          onPress={() => {
            list.current?.scrollToOffset({ offset: 1_000 });
            setLastAction("Offset 1,000 pt");
          }}
        />
      </View>
      <List
        ref={list}
        data={hundredThousandRows}
        windowed
        itemExtent={30}
        keyExtractor={sectionKey}
        style={{ height: 180, borderWidth: 1, borderColor: accents.scroll }}
        renderItem={({ item }) => (
          <View
            style={{
              height: 30,
              paddingHorizontal: 6,
              justifyContent: "center",
            }}
          >
            <Text style={styles.listText}>{`Row ${item}`}</Text>
          </View>
        )}
      />
      <Text style={styles.caption}>
        Block JS, then wheel quickly to see placeholders.
      </Text>
      <NativeButton
        title="Block JS 2 s"
        color="#e03131"
        onPress={() => {
          blockJs(2_000);
          setLastAction("Blocked JS for 2 s");
        }}
      />
      <Text style={styles.caption}>
        Measured chat · Send appends and follows in one commit.
      </Text>
      <List
        ref={chat}
        data={messages}
        estimatedItemExtent={40}
        keyExtractor={(message) => message}
        style={{ height: 140, borderWidth: 1, borderColor: accents.scroll }}
        renderItem={({ item }) => (
          <View style={{ padding: 8, backgroundColor: "#ebfbee" }}>
            <Text style={lightStyles.listText}>{item}</Text>
          </View>
        )}
      />
      <NativeButton
        title="Send"
        onPress={() => {
          setMessages((previous) => [
            ...previous,
            `Message ${previous.length + 1}`,
          ]);
          chat.current?.scrollToEnd();
          setLastAction("Send · appended and followed");
        }}
      />
      <Text style={styles.caption}>
        Pick a section · first item clears the sticky header.
      </Text>
      <View style={styles.row}>
        {scrollSections.map((section, sectionIndex) => (
          <NativeButton
            key={section.key}
            title={`Section ${section.key}`}
            onPress={() => {
              sectionList.current?.scrollToLocation({
                sectionIndex,
                itemIndex: 0,
              });
              setLastAction(`Section ${section.key}`);
            }}
          />
        ))}
      </View>
      <SectionList
        ref={sectionList}
        sections={scrollSections}
        itemExtent={30}
        stickySectionHeadersEnabled
        keyExtractor={sectionKey}
        style={{ height: 150, borderWidth: 1, borderColor: accents.sections }}
        renderSectionHeader={({ section }) => (
          <View
            style={{
              height: 30,
              paddingHorizontal: 6,
              justifyContent: "center",
              backgroundColor: "#dbe4ff",
            }}
          >
            <Text style={lightStyles.listText}>{`Section ${section.key}`}</Text>
          </View>
        )}
        renderItem={({ item, section }) => (
          <View
            style={{
              height: 30,
              paddingHorizontal: 6,
              justifyContent: "center",
            }}
          >
            <Text
              style={styles.listText}
            >{`${section.key} · Item ${item}`}</Text>
          </View>
        )}
      />
      <Text style={styles.caption}>{`Last action: ${lastAction}`}</Text>
    </Card>
  );
}

const ARTICLE = [
  "Selection is native. Dragging, double-clicking a word and triple-clicking a paragraph all run in Rust, so they keep working while JS is blocked.",
  "Copy writes exactly the selected characters, across nested spans and line breaks. Select All selects the paragraph that owns the selection.",
  "Scroll this view with the wheel and the selection scrolls with its text.",
].join("\n\n");

function SelectableTextSection(): ReactNode {
  const styles = useStyles();
  const [dialog, setDialog] = useState(false);
  const [maps, setMaps] = useState(0);
  const [rows, setRows] = useState(0);
  return (
    <Card number={25} title="Selectable text" accent={accents.text}>
      <Text style={styles.caption}>
        Drag, double- or triple-click to select. Cmd+C copies; Cmd+A selects the
        whole paragraph.
      </Text>
      <Text selectable style={styles.error}>
        Error E1042: the bundle signature does not match the public key.
      </Text>
      <Text selectable style={styles.listText}>
        {"Ship to "}
        <Text style={styles.link}>Ada Lovelace</Text>
        {"\n12 Marylebone Road, London\n"}
        <Text
          style={styles.hoverLink}
          hoverStyle={styles.hoverLinkHover}
          onPress={() => setMaps((value) => value + 1)}
        >
          Open in Maps
        </Text>
      </Text>
      <ScrollView
        style={{ height: 90, borderWidth: 1, borderColor: accents.text }}
        contentContainerStyle={{ padding: 6 }}
      >
        <Text selectable style={styles.listText}>
          {ARTICLE}
        </Text>
      </ScrollView>
      <Pressable
        style={styles.pressable}
        hoverStyle={styles.pressableHover}
        onPress={() => setRows((value) => value + 1)}
      >
        <Text style={styles.buttonLabel}>
          This row is a Pressable, so its text never selects
        </Text>
      </Pressable>
      <NativeButton title="Open dialog" onPress={() => setDialog(true)} />
      <Text style={styles.caption}>
        {`Map link presses: ${maps} · row presses: ${rows}`}
      </Text>
      {dialog && (
        <Modal
          transparent
          accessibilityLabel="Selectable text dialog"
          onRequestClose={() => setDialog(false)}
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 320,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text selectable>Order 7F3K-22Q9 is confirmed.</Text>
              <NativeButton title="Close" onPress={() => setDialog(false)} />
            </View>
          </View>
        </Modal>
      )}
    </Card>
  );
}

const toolbarTools = [
  { glyph: "B", name: "Bold", tooltip: "Bold (⌘B)" },
  { glyph: "I", name: "Italic", tooltip: "Italic (⌘I)" },
  { glyph: "U", name: "Underline", tooltip: "Underline (⌘U)" },
  { glyph: "S", name: "Strikethrough", tooltip: "Strikethrough (⇧⌘X)" },
  { glyph: "¶", name: "Paragraph marks", tooltip: "Show paragraph marks" },
] as const;

const longTooltip =
  "Tooltips wrap at 300 points, so a long explanation becomes a tidy block instead of one line that runs off the window.\n" +
  "Explicit line breaks start a new line.\n\n" +
  "A blank line works too. Press, scroll or type to hide the tooltip; it stays hidden until the pointer moves to another control.";

const TOOLTIP_ROWS = 20;
const tooltipRows = Array.from({ length: TOOLTIP_ROWS }, (_, index) => index);

const tooltipStyles = StyleSheet.create({
  tool: {
    width: 28,
    height: 28,
    alignItems: "center",
    justifyContent: "center",
    borderRadius: 6,
    backgroundColor: "#f1f3f5",
    cursor: "pointer",
  },
  toolHover: { backgroundColor: "#dee2e6" },
  toolGlyph: { fontSize: 13, fontWeight: "bold", color: "#343a40" },
  edgeRow: { flexDirection: "row", justifyContent: "flex-end" },
  listRow: { height: 24, paddingHorizontal: 6, justifyContent: "center" },
});

function TooltipsSection(): ReactNode {
  const styles = useStyles();
  // Each press stores a fresh record, so pressing the same tool again re-renders
  // the card with equal declarations and sends no batch.
  const [lastTool, setLastTool] = useState({ name: "none" });
  const [dialog, setDialog] = useState(false);
  return (
    <Card number={26} title="Tooltips" accent={accents.press}>
      <Text style={styles.caption}>
        Rest the pointer on a tool for half a second, then slide along the
        toolbar: neighbours switch at once while a tooltip is shown.
      </Text>
      <View style={styles.row}>
        {toolbarTools.map((tool) => (
          <Pressable
            key={tool.name}
            accessibilityLabel={tool.name}
            tooltip={tool.tooltip}
            onPress={() => setLastTool({ name: tool.name })}
            style={tooltipStyles.tool}
            hoverStyle={tooltipStyles.toolHover}
          >
            <Text style={tooltipStyles.toolGlyph}>{tool.glyph}</Text>
          </Pressable>
        ))}
      </View>
      <Text>{`Last tool: ${lastTool.name}`}</Text>
      <View style={styles.row}>
        <Pressable
          accessibilityLabel="Long tooltip"
          tooltip={longTooltip}
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
        >
          <Text style={styles.buttonLabel}>Long tooltip</Text>
        </Pressable>
      </View>
      <Text tooltip="Plain text can carry a tooltip too.">
        Hover this sentence for a tooltip on Text.
      </Text>
      <List
        data={tooltipRows}
        itemExtent={24}
        keyExtractor={(item) => String(item)}
        style={{ height: 120, borderWidth: 1, borderColor: accents.press }}
        renderItem={({ item }) => (
          <View
            tooltip={`Row ${item + 1} of ${TOOLTIP_ROWS}`}
            style={tooltipStyles.listRow}
          >
            <Text style={styles.listText}>{`Row ${item + 1}`}</Text>
          </View>
        )}
      />
      <NativeButton
        title="Open tooltip dialog"
        onPress={() => setDialog(true)}
      />
      {dialog && (
        <Modal
          transparent
          accessibilityLabel="Tooltip dialog"
          onRequestClose={() => setDialog(false)}
        >
          <View
            style={{
              flexGrow: 1,
              justifyContent: "center",
              alignItems: "center",
              backgroundColor: "#00000066",
            }}
          >
            <View
              style={[
                {
                  width: 280,
                  padding: 20,
                  gap: 12,
                  borderRadius: 8,
                },
                styles.dialog,
              ]}
            >
              <Text>Tooltips inside a dialog</Text>
              <View style={styles.row}>
                <Pressable
                  accessibilityLabel="Keep"
                  tooltip="Keeps the dialog open"
                  style={styles.pressable}
                  hoverStyle={styles.pressableHover}
                >
                  <Text style={styles.buttonLabel}>Keep</Text>
                </Pressable>
                <Pressable
                  accessibilityLabel="Close tooltip dialog"
                  tooltip="Closes this dialog"
                  onPress={() => setDialog(false)}
                  style={styles.pressable}
                  hoverStyle={styles.pressableHover}
                >
                  <Text style={styles.buttonLabel}>Close</Text>
                </Pressable>
              </View>
            </View>
          </View>
        </Modal>
      )}
      <Text style={styles.caption}>
        Near a window edge a tooltip flips above the pointer or slides back
        inside. Try the button on the right, or scroll this card to the window
        bottom.
      </Text>
      <View style={tooltipStyles.edgeRow}>
        <Pressable
          accessibilityLabel="Edge"
          tooltip="This tooltip stays inside the window near its right edge."
          style={styles.pressable}
          hoverStyle={styles.pressableHover}
        >
          <Text style={styles.buttonLabel}>Edge</Text>
        </Pressable>
      </View>
    </Card>
  );
}

function HostApisSection(): ReactNode {
  const styles = useStyles();
  // This small toolbar card owns the subscriptions; Gallery and list cards do not.
  const { width } = useWindowDimensions();
  const scheme = useColorScheme();
  const compact = width < 900;
  const [copy, setCopy] = useState("Copy: ready");
  const [read, setRead] = useState("Read: ready");
  const [query, setQuery] = useState("Can open: ready");
  const [open, setOpen] = useState("Open: ready");
  const errorCode = (error: unknown): string =>
    typeof error === "object" && error !== null && "code" in error
      ? String(error.code)
      : "unknown_error";
  return (
    <Card number={27} title="Host APIs" accent={accents.controls}>
      <View style={{ flexDirection: compact ? "column" : "row", gap: 6 }}>
        <View
          style={{
            width: 18,
            height: 18,
            borderRadius: 3,
            backgroundColor: scheme === "dark" ? "#212529" : "#dee2e6",
          }}
        />
        <Text style={styles.caption}>
          {`Host toolbar: ${compact ? "compact" : "regular"}`}
        </Text>
        <Text
          style={styles.caption}
        >{`Color scheme: ${scheme ?? "unknown"}`}</Text>
      </View>
      <View style={{ gap: 6 }}>
        <NativeButton
          title="Copy sample text"
          onPress={() => {
            setCopy("Copy: pending");
            Clipboard.setString("Hello from Tansy Host APIs").then(
              () => setCopy("Copy: submitted (best effort)"),
              (error: unknown) => setCopy(`Copy: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{copy}</Text>
        <NativeButton
          title="Read clipboard"
          onPress={() => {
            setRead("Read: pending");
            Clipboard.getString().then(
              () => setRead("Read: completed"),
              (error: unknown) => setRead(`Read: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{read}</Text>
        <NativeButton
          title="Can open https://example.com?"
          onPress={() => {
            setQuery("Can open: pending");
            Linking.canOpenURL("https://example.com").then(
              (available) => setQuery(`Can open: ${available}`),
              (error: unknown) => setQuery(`Can open: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{query}</Text>
        <NativeButton
          title="Open https://example.com"
          onPress={() => {
            setOpen("Open: pending");
            Linking.openURL("https://example.com").then(
              () => setOpen("Open: accepted by OS"),
              (error: unknown) => setOpen(`Open: ${errorCode(error)}`),
            );
          }}
        />
        <Text style={styles.caption}>{open}</Text>
      </View>
    </Card>
  );
}

const densitySegments = [
  "Tight",
  "Regular",
  "Roomy",
  { label: "Spacious", enabled: false },
];

const layoutSegments = ["List", "Grid", "Columns"];

function segmentLabel(segment: string | { label: string } | undefined): string {
  if (segment === undefined) return "none";
  return typeof segment === "string" ? segment : segment.label;
}

const zoomTools = ["Zoom out", "Actual size", "Zoom in"] as const;

const segmentStyles = StyleSheet.create({
  // Focus only recolours a border that is always there, so tools never shift.
  tool: {
    paddingHorizontal: 8,
    paddingVertical: 3,
    borderWidth: 2,
    borderColor: "transparent",
    borderRadius: 6,
    backgroundColor: "#f3f0ff",
    cursor: "pointer",
  },
  toolFocus: { borderColor: accents.segments },
  toolLabel: { fontSize: 12, color: "#2b2a26" },
});

function SegmentsSection(): ReactNode {
  const styles = useStyles();
  const [density, setDensity] = useState(0);
  const [layout, setLayout] = useState(0);
  const [shipping, setShipping] = useState<string | number>("Standard");
  const [alignment, setAlignment] = useState<string | number>("Left");
  // Each press stores a fresh record, so pressing the same tool again re-renders
  // the card, every group included, with equal declarations and sends no batch.
  const [lastTool, setLastTool] = useState({ name: "none" });
  return (
    <Card number={28} title="Segments & radios" accent={accents.segments}>
      <Text style={styles.caption}>
        Tab enters each group once, on its selection. Arrows move focus and
        Space selects; in the Layout control and both radio groups, arrows
        select as they move.
      </Text>
      <SegmentedControl
        accessibilityLabel="Density"
        values={densitySegments}
        selectedIndex={density}
        onValueChange={(_value, index) => setDensity(index)}
      />
      <SegmentedControl
        accessibilityLabel="Layout"
        values={layoutSegments}
        selectionFollowsFocus
        selectedIndex={layout}
        onValueChange={(_value, index) => setLayout(index)}
      />
      <Text style={styles.caption}>
        {`Density: ${segmentLabel(densitySegments[density])} · Layout: ${segmentLabel(layoutSegments[layout])}`}
      </Text>
      <RadioGroup
        accessibilityLabel="Shipping"
        value={shipping}
        onValueChange={setShipping}
      >
        <RadioGroup.Item value="Standard" label="Standard" />
        <RadioGroup.Item value="Express" label="Express" />
        <RadioGroup.Item value="Overnight" label="Overnight" />
      </RadioGroup>
      <RadioGroup
        accessibilityLabel="Alignment"
        orientation="horizontal"
        value={alignment}
        onValueChange={setAlignment}
      >
        <RadioGroup.Item value="Left" label="Left" />
        <RadioGroup.Item value="Center" label="Center" />
        <RadioGroup.Item value="Right" label="Right" />
        <RadioGroup.Item value="Justify" label="Justify" enabled={false} />
      </RadioGroup>
      <Text style={styles.caption}>
        {`Shipping: ${shipping} · Alignment: ${alignment}`}
      </Text>
      <View
        focusGroup={{
          orientation: "horizontal",
          wrap: false,
          activation: "manual",
        }}
        accessibilityRole="toolbar"
        accessibilityLabel="Zoom"
        style={styles.row}
      >
        {zoomTools.map((tool) => (
          <Pressable
            key={tool}
            accessibilityLabel={tool}
            onPress={() => setLastTool({ name: tool })}
            style={segmentStyles.tool}
            focusStyle={segmentStyles.toolFocus}
          >
            <Text style={segmentStyles.toolLabel}>{tool}</Text>
          </Pressable>
        ))}
      </View>
      <Text style={styles.caption}>{`Last tool: ${lastTool.name}`}</Text>
    </Card>
  );
}

function FileDropSection(): ReactNode {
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
          style={{ width: 160, height: 100 }}
          onError={(event) => setError(`Preview error: ${event.code}`)}
        />
      ) : null}
      <Text style={styles.caption}>
        {error || "Preview: first file in the last drop"}
      </Text>
    </Card>
  );
}

function ReorderSection(): ReactNode {
  const styles = useStyles();
  const [shortRows, setShortRows] = useState(() =>
    Array.from({ length: 8 }, (_, index) => index),
  );
  const [longRows, setLongRows] = useState(() =>
    Array.from({ length: 10_000 }, (_, index) => index),
  );
  const [status, setStatus] = useState("Last reorder: none");
  const [, rerender] = useState(0);
  const move = (
    rows: readonly number[],
    from: number,
    to: number,
    item: number,
  ) => {
    const next = rows.slice();
    next.splice(from, 1);
    next.splice(to, 0, item);
    return next;
  };
  const row = (item: number, label: string) => (
    <View
      focusable
      accessibilityLabel={`${label} row ${item + 1}`}
      style={{
        height: 28,
        paddingHorizontal: 6,
        justifyContent: "center",
        borderWidth: 2,
        borderColor: "transparent",
      }}
      focusStyle={{ borderColor: "#4263eb" }}
    >
      <Text style={styles.listText}>{`${label} row ${item + 1}`}</Text>
    </View>
  );
  return (
    <Card number={30} title="Reorder" accent={accents.sections}>
      <Text style={styles.caption}>
        Drag a row to move it, Escape cancels, Option+Up/Down moves the focused
        row. Hold near the edge of the 10,000-row list to auto-scroll.
      </Text>
      <Text style={styles.caption}>{status}</Text>
      <List
        data={shortRows}
        itemExtent={28}
        keyExtractor={String}
        style={{ height: 224 }}
        onReorder={({ from, to, item, input }) => {
          setShortRows((rows) => move(rows, from, to, item));
          setStatus(
            `Last reorder: short {from: ${from}, to: ${to}, input: ${input}}`,
          );
        }}
        renderItem={({ item }) => row(item, "Short")}
      />
      <Text style={styles.caption}>
        10,000 rows · windowed auto-scroll check
      </Text>
      <List
        data={longRows}
        windowed
        initialNumToRender={12}
        itemExtent={28}
        keyExtractor={String}
        style={{ height: 168 }}
        onReorder={({ from, to, item, input }) => {
          setLongRows((rows) => move(rows, from, to, item));
          setStatus(
            `Last reorder: windowed {from: ${from}, to: ${to}, input: ${input}}`,
          );
        }}
        renderItem={({ item }) => row(item, "Windowed")}
      />
      <NativeButton
        title="Re-render reorder"
        onPress={() => rerender((value) => value + 1)}
      />
    </Card>
  );
}

function PopoverSection(): ReactNode {
  const styles = useStyles();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("Untitled");
  const [draft, setDraft] = useState(name);
  const [status, setStatus] = useState("none");
  const close = (reason: string) => {
    setOpen(false);
    setStatus(reason);
  };
  const save = () => {
    setName(draft);
    close("saved");
  };
  return (
    <Card number={31} title="Popover" accent={accents.controls}>
      <Text style={styles.caption}>
        Rename opens a short form in a popover. Tab moves between its controls
        and wraps inside it; Escape or a press outside closes it and focus
        returns to the button.
      </Text>
      <View style={styles.row}>
        <Popover
          visible={open}
          anchor={
            <NativeButton
              title="Rename…"
              onPress={() => {
                setDraft(name);
                setOpen(true);
              }}
            />
          }
          offset={4}
          onRequestClose={() => close("dismissed")}
          accessibilityLabel="Rename"
          style={{ width: 240, gap: 8 }}
        >
          <Text>Name</Text>
          <TextInput
            value={draft}
            onChangeText={setDraft}
            onSubmit={save}
            accessibilityLabel="Name"
            style={styles.field}
            focusStyle={styles.fieldFocus}
          />
          <View style={[styles.row, { justifyContent: "flex-end" }]}>
            <NativeButton
              title="Cancel"
              color="#868e96"
              onPress={() => close("cancelled")}
            />
            <NativeButton title="Save" onPress={save} />
          </View>
        </Popover>
      </View>
      <Text
        style={styles.caption}
      >{`Name: ${name} · Last close: ${status}`}</Text>
    </Card>
  );
}

function DisclosureSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={32} title="Disclosure" accent={accents.controls}>
      <Text style={styles.caption}>
        Type a draft, then collapse and expand Details: the field keeps its
        text. Tab to the header and use Space or Enter to toggle it.
      </Text>
      <DisclosureGroup title={<Text>Details</Text>} defaultExpanded>
        <TextInput
          defaultValue="This draft survives collapse"
          accessibilityLabel="Disclosure draft"
          style={styles.field}
          focusStyle={styles.fieldFocus}
        />
      </DisclosureGroup>
      <DisclosureGroup title={<Text>Unavailable options</Text>} disabled>
        <Text>These options are currently unavailable.</Text>
      </DisclosureGroup>
    </Card>
  );
}

function TabsSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={33} title="Tabs" accent={accents.controls}>
      <Text style={styles.caption}>
        Switch tabs with Left and Right. The draft stays mounted while hidden.
      </Text>
      <Tabs
        accessibilityLabel="Document tabs"
        style={{ gap: 6 }}
        items={[
          {
            key: "draft",
            title: "Draft",
            children: (
              <TextInput
                defaultValue="This draft survives tab switches"
                accessibilityLabel="Tabs draft"
                style={styles.field}
                focusStyle={styles.fieldFocus}
              />
            ),
          },
          {
            key: "preview",
            title: "Preview",
            children: <Text>Preview your document here.</Text>,
          },
          {
            key: "settings",
            title: "Settings",
            children: <Text>Document settings.</Text>,
          },
        ]}
      />
    </Card>
  );
}

const searchNames = [
  "Ada",
  "Alan",
  "Alice",
  "Barbara",
  "Charles",
  "Claude",
  "Donald",
  "Dorothy",
  "Edith",
  "Edsger",
  "Evelyn",
  "Frances",
  "George",
  "Grace",
  "Hedy",
  "Jean",
  "Joan",
  "John",
  "Karen",
  "Katherine",
  "Ken",
  "Leslie",
  "Linus",
  "Margaret",
  "Mary",
  "Niklaus",
  "Radia",
  "Sophie",
  "Tim",
  "Vint",
];

function SplitViewSection(): ReactNode {
  const styles = useStyles();
  const split = useRef<SplitViewHandle>(null);
  const [panes, setPanes] = useState<Record<string, SplitPaneState>>({});
  const [inner, setInner] = useState<Record<string, SplitPaneState>>({});
  const [collapsed, setCollapsed] = useState(false);
  const status = (states: Record<string, SplitPaneState>) =>
    Object.entries(states)
      .map(
        ([id, state]) =>
          `${id}: ${Math.round(state.size)} pt${state.collapsed ? " (collapsed)" : ""}`,
      )
      .join(" · ") || "Drag a divider to report pane sizes";
  return (
    <Card number={36} title="SplitView" accent={accents.controls}>
      <NativeButton
        title="Toggle sidebar"
        onPress={() => split.current?.togglePane("sidebar")}
      />
      <Text>{`Sidebar collapsed: ${collapsed}`}</Text>
      <Text style={styles.caption}>{status(panes)}</Text>
      <SplitView
        ref={split}
        style={{ height: 240 }}
        onPanesChange={(next) => {
          setPanes(next);
          if (next.sidebar) setCollapsed(next.sidebar.collapsed);
        }}
      >
        <SplitView.Pane
          id="sidebar"
          defaultSize={90}
          minSize={60}
          maxSize={140}
          holdingPriority={260}
          collapsible
          onCollapsedChange={setCollapsed}
        >
          <Text>Sidebar</Text>
          <Text style={styles.caption}>Drag to collapse</Text>
        </SplitView.Pane>
        <SplitView.Pane id="content" minSize={90}>
          <SplitView
            direction="column"
            style={{ flexGrow: 1 }}
            onPanesChange={setInner}
          >
            <SplitView.Pane id="editor" minSize={40} defaultSize={140}>
              <Text>Content editor</Text>
            </SplitView.Pane>
            <SplitView.Pane id="console" minSize={40}>
              <Text>Console</Text>
            </SplitView.Pane>
          </SplitView>
        </SplitView.Pane>
        <SplitView.Pane
          id="inspector"
          defaultSize={75}
          minSize={50}
          maxSize={120}
          holdingPriority={270}
        >
          <Text>Inspector</Text>
        </SplitView.Pane>
      </SplitView>
      <Text style={styles.caption}>{status(inner)}</Text>
    </Card>
  );
}

function SearchSection(): ReactNode {
  const [query, setQuery] = useState("");
  const [submitted, setSubmitted] = useState("");
  const [clears, setClears] = useState(0);
  const matches = searchNames.filter((name) =>
    name.toLowerCase().includes(query.toLowerCase()),
  );
  return (
    <Card number={35} title="Search" accent={accents.controls}>
      <SearchField
        accessibilityLabel="Search names"
        value={query}
        onChangeText={setQuery}
        onSubmit={setSubmitted}
        onClear={() => setClears((count) => count + 1)}
      />
      <Text>{`Submitted: ${submitted || "none"} · Clears: ${clears}`}</Text>
      <Text>{`${matches.length} matches: ${matches.join(", ")}`}</Text>
    </Card>
  );
}

const comboFruits = [
  "Apple",
  "Apricot",
  "Banana",
  "Blueberry",
  "Cherry",
  "Grape",
  "Kiwi",
  "Mango",
  "Orange",
  "Peach",
];

// 25 × 40 = 1,000 catalogue entries, filtered to at most 200 per keystroke.
const comboShades =
  "Amber Azure Black Blue Bronze Coral Crimson Cyan Gold Gray Green Indigo Ivory Jade Lemon Lilac Lime Navy Olive Pink Plum Red Rose Ruby Teal".split(
    " ",
  );
const comboThings =
  "anchor arrow badge banner basket beacon bell bottle bucket button candle carpet chair clock compass crown cup desk drum feather flag globe hammer helmet kettle key ladder lamp lantern mirror needle pencil pillow ribbon rocket saddle shell shield spoon violin".split(
    " ",
  );
const comboCatalog = comboShades.flatMap((shade) =>
  comboThings.map((thing) => `${shade} ${thing}`),
);
const COMBO_MATCH_LIMIT = 200;

function ComboBoxSection(): ReactNode {
  const styles = useStyles();
  const [status, setStatus] = useState("none");
  const [plain, setPlain] = useState("none");
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState("none");
  const needle = query.toLowerCase();
  const matches = comboCatalog
    .filter((entry) => entry.toLowerCase().includes(needle))
    .slice(0, COMBO_MATCH_LIMIT);
  return (
    <Card number={41} title="ComboBox" accent={accents.controls}>
      <Text style={styles.caption}>
        Down or the chevron opens the list; Up/Down, Enter, Escape and clicks
        are native. Fruit completes inline, the second field does not; the
        catalogue filters 1,000 entries.
      </Text>
      <ComboBox
        accessibilityLabel="Fruit"
        placeholder="Fruit"
        items={comboFruits}
        completes
        onSelect={(item) => setStatus(`selected ${item}`)}
        onSubmit={(text) => setStatus(`submitted ${text || "nothing"}`)}
        style={{ width: 200 }}
      />
      <Text>{`Fruit: ${status}`}</Text>
      <ComboBox
        accessibilityLabel="Fruit, no completion"
        placeholder="Fruit (completes off)"
        items={comboFruits}
        onSelect={(item) => setPlain(`selected ${item}`)}
        onSubmit={(text) => setPlain(`submitted ${text || "nothing"}`)}
        style={{ width: 200 }}
      />
      <Text>{`No completion: ${plain}`}</Text>
      <ComboBox
        accessibilityLabel="Catalogue"
        placeholder="Search 1,000 entries"
        items={matches}
        value={query}
        openOnType
        onChangeText={setQuery}
        onSelect={(item) => {
          setQuery(item);
          setPicked(item);
        }}
        style={{ width: 240 }}
      />
      <Text>{`Catalogue: ${matches.length} matches · picked ${picked}`}</Text>
    </Card>
  );
}

function DatePickerSection(): ReactNode {
  const styles = useStyles();
  const [due, setDue] = useState("2026-11-17");
  const [small, setSmall] = useState("2026-11-17");
  const [bounded, setBounded] = useState("2026-03-19");
  const [trip, setTrip] = useState("2026-07-01");
  const [meeting, setMeeting] = useState("2026-11-20");
  const [day, setDay] = useState("2026-11-17");
  return (
    <Card number={42} title="DatePicker" accent={accents.controls}>
      <Text style={styles.caption}>
        A native date field: click or Tab to a segment, type digits or press Up
        and Down. Each value below is the ISO date JS last received.
      </Text>
      <View style={styles.row}>
        <DatePicker
          value={due}
          onChange={setDue}
          accessibilityLabel="Due date"
        />
        <Text style={styles.stepperReadout}>{`Due: ${due}`}</Text>
      </View>
      <View style={styles.row}>
        <DatePicker
          value={small}
          onChange={setSmall}
          style={{ fontSize: 11 }}
          accessibilityLabel="Small date"
        />
        <Text style={styles.stepperReadout}>{`Small: ${small}`}</Text>
      </View>
      <View style={styles.row}>
        <DatePicker
          value={bounded}
          onChange={setBounded}
          minimumDate="2026-03-10"
          maximumDate="2026-03-20"
          accessibilityLabel="Bounded date"
        />
        <Text style={styles.stepperReadout}>{`Bounded: ${bounded}`}</Text>
      </View>
      <Text style={styles.caption}>
        11 pt above; March 10 to 20 here, where an arrow at a bound does nothing
        and never dims.
      </Text>
      <View style={styles.row}>
        <DatePicker
          display="field"
          defaultValue="2026-07-01"
          minimumDate="2026-06-01"
          maximumDate="2026-08-31"
          onChange={setTrip}
          accessibilityLabel="Trip start"
        />
        <Text style={styles.stepperReadout}>{`Trip: ${trip}`}</Text>
      </View>
      <Text style={styles.caption}>No arrows; June to August only.</Text>
      <View style={styles.row}>
        <DatePicker
          defaultValue="2026-01-01"
          disabled
          accessibilityLabel="Locked date"
        />
        <Text style={styles.caption}>Disabled</Text>
      </View>
      <View style={styles.row}>
        <DatePicker
          calendarOverlay
          value={meeting}
          onChange={setMeeting}
          accessibilityLabel="Meeting"
        />
        <Text style={styles.stepperReadout}>{`Meeting: ${meeting}`}</Text>
      </View>
      <Text style={styles.caption}>
        A click opens the calendar and Return opens or closes it; a day click
        sets the date and keeps it open; Escape or a click outside closes it.
      </Text>
      <Text style={styles.stepperReadout}>{`Day: ${day}`}</Text>
      <DateCalendar
        value={day}
        onChange={setDay}
        minimumDate="2026-01-01"
        maximumDate="2026-12-31"
        accessibilityLabel="Day"
      />
      <Text style={styles.caption}>
        Arrows move a day or a week; 2026 only.
      </Text>
    </Card>
  );
}

const mailFolders: readonly Section<string>[] = [
  { key: "Mailboxes", data: ["Inbox", "Sent", "Drafts"] },
  { key: "Saved", data: ["Archive", "Flagged"] },
];

function SelectionSection(): ReactNode {
  const styles = useStyles();
  const [folderSelection, setFolderSelection] = useState<
    ListSelection | readonly string[]
  >(["Inbox"]);
  const [folderKey, setFolderKey] = useState<string | null>("Inbox");
  const [mailStatus, setMailStatus] = useState(
    "Selected: 0 · anchor: none · cursor: none",
  );
  const [lastOpened, setLastOpened] = useState("none");
  const [stalls, setStalls] = useState(0);
  return (
    <Card number={34} title="Selection" accent={accents.list}>
      <Text style={styles.caption}>
        Click, Cmd-click or Shift-click mail; try Shift+Down and Cmd+A.
        Double-click to open. Native selection keeps moving while JS is busy;
        the status catches up afterwards.
      </Text>
      <Pressable
        accessibilityLabel="Busy JS 2 s"
        style={[styles.pressable, styles.stall]}
        hoverStyle={styles.stallHover}
        pressedStyle={styles.stallPressed}
        onPress={() => {
          blockJs(2000);
          setStalls((value) => value + 1);
        }}
      >
        <Text style={styles.buttonLabel}>Busy JS 2 s</Text>
      </Pressable>
      <Text style={styles.caption}>{`JS stalls completed: ${stalls}`}</Text>
      <Text
        style={styles.caption}
      >{`Selected folder key: ${folderKey ?? "none"}`}</Text>
      <View style={{ flexDirection: "row", gap: 6 }}>
        <SectionList
          sections={mailFolders}
          itemExtent={28}
          selectionMode="single"
          selection={folderSelection}
          onSelectionChange={(selection) => {
            setFolderSelection(selection);
            setFolderKey(selection.keys().next().value ?? null);
          }}
          keyExtractor={(item) => item}
          style={{ width: 100, height: 240 }}
          renderSectionHeader={({ section }) => (
            <Text style={[styles.caption, { height: 28, padding: 4 }]}>
              {section.key}
            </Text>
          )}
          renderItem={({ item }) => (
            <Text
              style={{ height: 28, padding: 4, fontSize: 12 }}
              selectedStyle={{ color: "#ffffff" }}
            >
              {item}
            </Text>
          )}
        />
        <List
          data={hundredThousandRows}
          windowed
          itemExtent={48}
          selectionMode="multiple"
          defaultSelection={["0"]}
          onSelectionChange={(selection) => {
            setMailStatus(
              `Selected: ${selection.size} · anchor: ${selection.anchor ?? "none"} · cursor: ${selection.cursor ?? "none"}`,
            );
          }}
          onRowAction={({ item }) => setLastOpened(`mail ${item + 1}`)}
          keyExtractor={(item) => String(item)}
          style={{ flexGrow: 1, flexBasis: 0, minWidth: 0, height: 240 }}
          renderItem={({ item }) => (
            <View style={{ height: 48, padding: 4, justifyContent: "center" }}>
              <Text style={styles.mailRow} selectedStyle={{ color: "#ffffff" }}>
                {`Sender ${item % 100} · Update ${item + 1}`}
              </Text>
              <Text
                style={styles.caption}
                selectedStyle={{ color: "#ffffff" }}
              >{`Subject: Project mail ${item + 1}`}</Text>
            </View>
          )}
        />
      </View>
      <Text style={styles.caption}>100,000 mail rows · windowed</Text>
      <Text style={styles.caption}>{mailStatus}</Text>
      <Text style={styles.caption}>{`Last opened row: ${lastOpened}`}</Text>
    </Card>
  );
}

type FileTree = OutlineListProps<string>["items"];

// Keys are paths, so they are globally unique and stable; a trailing slash marks a
// folder, and an empty folder is a leaf.
const file = (path: string): FileTree[number] => ({
  key: path,
  value: path.slice(path.lastIndexOf("/") + 1),
});
const folder = (path: string, children: FileTree): FileTree[number] => ({
  key: path,
  value: `${path.slice(path.lastIndexOf("/") + 1)}/`,
  children,
});
const fileTree: FileTree = [
  folder("src", [
    folder("src/components", [
      file("src/components/Button.tsx"),
      file("src/components/List.tsx"),
      file("src/components/Outline.tsx"),
    ]),
    folder("src/hooks", []),
    file("src/index.ts"),
    folder("src/styles", [
      file("src/styles/theme.ts"),
      file("src/styles/tokens.ts"),
    ]),
  ]),
  folder("docs", [
    file("docs/guide.md"),
    folder("docs/api", [file("docs/api/list.md"), file("docs/api/outline.md")]),
    folder("docs/drafts", []),
  ]),
  folder("assets", [
    folder("assets/icons", [
      file("assets/icons/add.svg"),
      file("assets/icons/remove.svg"),
    ]),
    folder("assets/fonts", []),
  ]),
  folder("tests", [
    folder("tests/unit", [file("tests/unit/outline.test.ts")]),
    file("tests/smoke.test.ts"),
  ]),
  file("package.json"),
];
const fileTreeWithoutTests = fileTree.filter((item) => item.key !== "tests");
const NO_EXPANDED: ReadonlySet<string> = new Set();

/** Keys of every item with children, visited without recursion. */
function branchKeys(items: FileTree): ReadonlySet<string> {
  const keys = new Set<string>();
  const pending = [...items];
  for (let next = pending.pop(); next !== undefined; next = pending.pop()) {
    if (next.children !== undefined && next.children.length > 0) {
      keys.add(next.key);
      pending.push(...next.children);
    }
  }
  return keys;
}

function OutlineSection(): ReactNode {
  const styles = useStyles();
  const [withTests, setWithTests] = useState(true);
  const [expanded, setExpanded] = useState(NO_EXPANDED);
  const [selected, setSelected] = useState<string | null>(null);
  const items = withTests ? fileTree : fileTreeWithoutTests;
  return (
    <Card number={37} title="Outline" accent={accents.list}>
      <Text style={styles.caption}>
        Right and Left open, close and walk folders; Option adds the subtree.
        Removing tests/ keeps its expanded keys, which are ignored until it
        returns.
      </Text>
      <View style={styles.row}>
        <NativeButton
          title="Expand all"
          onPress={() => setExpanded(branchKeys(items))}
        />
        <NativeButton
          title="Collapse all"
          onPress={() => setExpanded(NO_EXPANDED)}
        />
        <NativeButton
          title={withTests ? "Remove tests/" : "Restore tests/"}
          onPress={() => setWithTests(!withTests)}
        />
      </View>
      <Text style={styles.caption}>
        {`Selected: ${selected ?? "none"} · expanded keys: ${expanded.size}`}
      </Text>
      <OutlineList
        items={items}
        accessibilityLabel="Project files"
        itemExtent={22}
        selectionMode="single"
        expandedKeys={expanded}
        onExpandedKeysChange={setExpanded}
        onSelectionChange={(selection) =>
          setSelected(selection.keys().next().value ?? null)
        }
        style={{ height: 220 }}
        // Native draws the indentation and disclosure triangles in each row's gutter.
        renderItem={({ item }) => (
          <Text style={styles.outlineRow} selectedStyle={{ color: "#ffffff" }}>
            {item}
          </Text>
        )}
      />
    </Card>
  );
}

/** How long card 39's stall button blocks the JS thread. */
const STEPPER_STALL_MS = 3_000;

/** Card 39's minutes field text for a value, as the stepper reports it. */
function minutesText(value: number): string {
  return String(value).padStart(2, "0");
}

function StepperSection(): ReactNode {
  const styles = useStyles();
  const [copies, setCopies] = useState(1);
  const [minutes, setMinutes] = useState(30);
  const [minutesDraft, setMinutesDraft] = useState(minutesText(30));
  const [reported, setReported] = useState<number | null>(null);
  const [stalls, setStalls] = useState(0);
  const stepMinutes = (value: number) => {
    setMinutes(value);
    setMinutesDraft(minutesText(value));
  };
  // The field edits the same value; text that is not a whole minute stays a draft.
  const typeMinutes = (text: string) => {
    setMinutesDraft(text);
    const value = Number(text);
    if (/^\d{1,2}$/.test(text) && value <= 59) setMinutes(value);
  };
  return (
    <Card number={39} title="Stepper" accent={accents.controls}>
      <Text style={styles.caption}>
        Native arrows: click one, hold it to repeat after 500 ms, or Tab to it
        and press Up or Down. The arrows draw no number; each value below is a
        JS Text or TextInput beside them.
      </Text>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>{`Copies: ${copies}`}</Text>
        <Stepper
          value={copies}
          onValueChange={setCopies}
          minimumValue={1}
          maximumValue={99}
          wraps={false}
          accessibilityLabel="Copies"
        />
        <Text style={styles.caption}>1 to 99, stops at the ends</Text>
      </View>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>Minutes:</Text>
        <TextInput
          value={minutesDraft}
          onChangeText={typeMinutes}
          maxLength={2}
          accessibilityLabel="Minutes field"
          style={styles.stepperField}
          focusStyle={styles.fieldFocus}
        />
        <Stepper
          value={minutes}
          onValueChange={stepMinutes}
          maximumValue={59}
          wraps
          accessibilityLabel="Minutes"
        />
        <Text style={styles.caption}>0 to 59, wraps 59 → 0</Text>
      </View>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>Disabled: 5</Text>
        <Stepper defaultValue={5} disabled accessibilityLabel="Disabled" />
      </View>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>Uncontrolled:</Text>
        <Stepper
          defaultValue={10}
          step={5}
          maximumValue={100}
          onValueChange={setReported}
          accessibilityLabel="Uncontrolled, steps of 5"
        />
        <Text style={styles.stepperReadout}>
          {reported === null ? "no change yet" : String(reported)}
        </Text>
      </View>
      <View style={styles.row}>
        <NativeButton
          title="Stall JS 3 s"
          onPress={() => {
            blockJs(STEPPER_STALL_MS);
            setStalls((value) => value + 1);
          }}
        />
        <Text style={styles.caption}>{`stalls ${stalls}`}</Text>
      </View>
      <Text style={styles.caption}>
        While JS is stalled the arrows, hold-to-repeat and keys keep stepping
        natively, but every number on this card is JS and freezes. When JS
        returns it receives only the latest value and the readouts jump to it.
      </Text>
    </Card>
  );
}

// Only indices are retained for 100k files; display strings exist for mounted cells.
const TABLE_FILES = hundredThousandRows;
const FILE_KINDS = ["Document", "Image", "PDF", "Spreadsheet"] as const;
const FILE_EXTENSIONS = ["txt", "png", "pdf", "csv"] as const;
const TABLE_WIDTHS: Readonly<Record<string, number>> = {
  name: 130,
  size: 65,
  kind: 85,
  date: 110,
};

function fileName(index: number): string {
  return `File ${String(index).padStart(6, "0")}.${FILE_EXTENSIONS[index % 4]}`;
}

function fileSize(index: number): number {
  return 1024 + ((index * 7919) % 10_000_000);
}

function fileDay(index: number): number {
  return (index * 37) % 3650;
}

function fileSortKey(index: number, column: string): number | string {
  switch (column) {
    // Zero-padded names have the same order as their indices.
    case "name":
      return index;
    case "size":
      return fileSize(index);
    case "kind":
      return FILE_KINDS[index % 4] ?? "";
    case "date":
      return fileDay(index);
    default:
      throw new Error(`Unknown file column: ${column}`);
  }
}

const FILE_COLUMNS: readonly TableColumn<number>[] = [
  {
    key: "name",
    title: "Name",
    width: 130,
    minWidth: 60,
    align: "start",
    sortable: true,
    renderCell: ({ item }) => <TableText>{fileName(item)}</TableText>,
  },
  {
    key: "size",
    title: "Size",
    width: 65,
    minWidth: 40,
    align: "end",
    sortable: true,
    renderCell: ({ item }) => (
      <TableText>{`${(fileSize(item) / 1024).toFixed(1)} KB`}</TableText>
    ),
  },
  {
    key: "kind",
    title: "Kind",
    width: 85,
    minWidth: 50,
    sortable: true,
    renderCell: ({ item }) => (
      <TableText>{FILE_KINDS[item % 4] ?? ""}</TableText>
    ),
  },
  {
    key: "date",
    title: "Date Modified",
    width: 110,
    minWidth: 70,
    sortable: { ascending: false },
    renderCell: ({ item }) => (
      <TableText>
        {new Date(Date.UTC(2020, 0, 1 + fileDay(item)))
          .toISOString()
          .slice(0, 10)}
      </TableText>
    ),
  },
];

function widthReadout(widths: Readonly<Record<string, number>>): string {
  return FILE_COLUMNS.map(
    ({ key, title }) => `${title}: ${(widths[key] ?? 0).toFixed(0)}`,
  ).join(" / ");
}

function TableSection(): ReactNode {
  const styles = useStyles();
  const table = useRef<TableHandle>(null);
  const [sorted, setSorted] = useState<{
    data: readonly number[];
    descriptors: readonly SortDescriptor[];
  }>({ data: TABLE_FILES, descriptors: [{ column: "name", ascending: true }] });
  const [widths, setWidths] = useState(TABLE_WIDTHS);
  const [persistedWidths, setPersistedWidths] = useState(TABLE_WIDTHS);
  const [selectedCount, setSelectedCount] = useState(0);
  const primary = sorted.descriptors[0];
  const sortTitle =
    primary?.column === "date"
      ? "Date"
      : FILE_COLUMNS.find(({ key }) => key === primary?.column)?.title;
  return (
    <Card number={40} title="Table" accent={accents.list}>
      <Text style={styles.caption}>
        100,000 files · drag column dividers to resize
      </Text>
      <Table
        ref={table}
        data={sorted.data}
        columns={FILE_COLUMNS}
        keyExtractor={String}
        sortDescriptors={sorted.descriptors}
        onSortDescriptorsChange={(descriptors) => {
          const descriptor = descriptors[0];
          if (!descriptor) throw new Error("Missing file sort descriptor");
          const data = TABLE_FILES.slice().sort((left, right) => {
            const leftKey = fileSortKey(left, descriptor.column);
            const rightKey = fileSortKey(right, descriptor.column);
            const comparison =
              leftKey < rightKey ? -1 : leftKey > rightKey ? 1 : 0;
            return comparison * (descriptor.ascending ? 1 : -1) || left - right;
          });
          setSorted({ data, descriptors });
        }}
        defaultColumnWidths={persistedWidths}
        onColumnWidthsChange={(snapshot, { active }) => {
          setWidths(snapshot);
          if (!active) setPersistedWidths(snapshot);
        }}
        selectionMode="multiple"
        onSelectionChange={(selection) => setSelectedCount(selection.size)}
        alternatingRowBackgrounds
        accessibilityLabel="100,000 files"
        style={{ height: 320 }}
      />
      <Text style={styles.caption}>{`${selectedCount} selected`}</Text>
      <Text
        style={styles.caption}
      >{`Sorted by ${sortTitle}, ${primary?.ascending ? "ascending" : "descending"}`}</Text>
      <Text style={styles.caption}>{`Widths · ${widthReadout(widths)}`}</Text>
      <Text
        style={styles.caption}
      >{`Saved · ${widthReadout(persistedWidths)}`}</Text>
      <NativeButton
        title="Reset widths"
        onPress={() => {
          // AppKit-like: the last column is not requested, so it alone takes
          // the remaining width. Requesting every column pins them all at one
          // holding tier, and native then scales them together to fit.
          for (const { key } of FILE_COLUMNS.slice(0, -1))
            table.current?.setColumnWidth(key, TABLE_WIDTHS[key] ?? 100);
        }}
      />
    </Card>
  );
}

/**
 * The window toolbar: first in the root column, so with `--titlebar transparent` it
 * fills the titlebar strip beside the traffic lights. Only plain Text and spacers sit
 * outside the items, so the title and counter drag the window like empty bar space.
 * The counter comes first among enabled items: its every press changes the bar.
 * A 1 pt hairline follows the bar in the root column.
 */
function GalleryToolbar(): ReactNode {
  const dark = useColorScheme() === "dark";
  const [presses, setPresses] = useState(0);
  const [pinned, setPinned] = useState(false);
  return (
    <>
      <Toolbar
        accessibilityLabel="Gallery toolbar"
        style={{ backgroundColor: dark ? "#2b2a27" : "#ebe6da" }}
      >
        {/* 15 pt bold: the window title size of a native unified toolbar (TL-0). */}
        <Text
          style={{
            fontSize: 15,
            fontWeight: "bold",
            color: dark ? "#f5f5f7" : "#1d1b16",
          }}
        >
          Gallery
        </Text>
        <Text
          style={{ fontSize: 12, color: dark ? "#a8a59c" : "#6b6556" }}
        >{`Toolbar presses: ${presses}`}</Text>
        {/* Flexible space before the items: a counter that grows moves no item. */}
        <ToolbarSpacer flexible />
        <ToolbarItem
          label="Count"
          accessibilityLabel="Count a toolbar press"
          onPress={() => setPresses((count) => count + 1)}
        />
        <ToolbarItem
          label="Pin"
          accessibilityLabel="Pin the gallery toolbar"
          selected={pinned}
          onPress={() => setPinned((value) => !value)}
        />
        <ToolbarItem
          label="Share"
          accessibilityLabel="Share gallery"
          disabled
          // Disabled drops the handler; if one ever ran, the throw reports it.
          onPress={() => {
            throw new Error("A disabled toolbar item was pressed");
          }}
        />
      </Toolbar>
      {/* Borders cover every side, so the bar's bottom edge is its own hairline. */}
      <View
        style={{ height: 1, backgroundColor: dark ? "#45433d" : "#d8d2c4" }}
      />
    </>
  );
}

// No hook here: a colour scheme change rerenders the bar, never the card page.
function Gallery(): ReactNode {
  return (
    <>
      <GalleryToolbar />
      <GalleryPage />
    </>
  );
}

function GalleryPage(): ReactNode {
  const styles = useStyles();
  return (
    <ScrollView style={{ flexGrow: 1 }} contentContainerStyle={styles.page}>
      <View style={styles.header}>
        <Text style={styles.title}>Tansy gallery</Text>
        <Text style={styles.subtitle}>
          Every style field, nested text, press targets, hidden toggling, a
          large scrolling list, nested scroll views and native hover, press and
          cursor styles. The page scrolls too.
        </Text>
      </View>
      <View style={styles.columns}>
        <View style={styles.column}>
          <FlexSection />
          <BoxSection />
          <SizingSection />
          <HoverSection />
          <MultilineSection />
          <SelectableTextSection />
          <SegmentsSection />
          <FileDropSection />
          <PopoverSection />
          <DisclosureSection />
          <TabsSection />
        </View>
        <View style={styles.column}>
          <PaintSection />
          <OpacitySection />
          <TextSection />
          <ScrollSection />
          <ControlsSection />
          <ActivitySection />
          <ProgressSection />
          <AlertSection />
          <SheetSection />
          <ButtonSection />
          <HostApisSection />
          <ReorderSection />
          <StepperSection />
          <ComboBoxSection />
          <DatePickerSection />
        </View>
        <View style={styles.column}>
          <PressSection />
          <HiddenSection />
          <ListSection />
          <FocusSection />
          <NativeListSection />
          <SectionListSection />
          <ListScrollingSection />
          <MenusSection />
          <PickersSection />
          <MenuBarSection />
          <TooltipsSection />
          <SelectionSection />
          <SearchSection />
          <SplitViewSection />
          {/* After card 34: its test finds the first single-selection list. */}
          <OutlineSection />
          <TableSection />
        </View>
      </View>
    </ScrollView>
  );
}

render(<Gallery />);
