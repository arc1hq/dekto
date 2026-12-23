import {
  Pressable,
  type Section,
  SectionList,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, lightStyles, useStyles } from "../kit.js";
import { sectionKey } from "../rows.js";
import { blockJs } from "../stall.js";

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

const verticalItem = {
  height: SECTION_ITEM_EXTENT,
  flexDirection: "row",
  justifyContent: "space-between",
  alignItems: "center",
  ...lightStyles.sectionFocusable,
  paddingHorizontal: 8,
} as const;
const horizontalItem = {
  width: SECTION_ITEM_WIDTH,
  flexGrow: 1,
  justifyContent: "center",
  ...lightStyles.sectionFocusable,
  paddingHorizontal: 8,
} as const;
const footer = {
  justifyContent: "center",
  paddingHorizontal: 8,
  backgroundColor: "#f1f3f5",
} as const;
// Registered, so every row shares one normalised style instead of keeping its own.
const rowStyles = StyleSheet.create({
  separator: { height: SECTION_SEPARATOR_EXTENT, backgroundColor: "#dee2e6" },
  columnSeparator: {
    width: SECTION_SEPARATOR_EXTENT,
    backgroundColor: "#dee2e6",
  },
  title: { fontSize: 13, fontWeight: "bold", color: "#364fc7" },
  item: { ...verticalItem, backgroundColor: "#ffffff" },
  pressedItem: { ...verticalItem, backgroundColor: "#fff3bf" },
  columnItem: { ...horizontalItem, backgroundColor: "#ffffff" },
  pressedColumnItem: { ...horizontalItem, backgroundColor: "#fff3bf" },
  itemHover: { backgroundColor: "#e7f5ff" },
  itemPressed: { backgroundColor: "#d0ebff" },
  footer: { height: SECTION_FOOTER_EXTENT, ...footer },
  columnFooter: { width: SECTION_FOOTER_WIDTH, ...footer },
});

function SectionItemSeparator(): ReactNode {
  return <View style={rowStyles.separator} />;
}

/** A horizontal list's row wrapper is a row, so its separator is a vertical line. */
function SectionColumnSeparator(): ReactNode {
  return <View style={rowStyles.columnSeparator} />;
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
      <Text style={rowStyles.title}>{`Section ${props.number}`}</Text>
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

export function SectionListSection(): ReactNode {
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
          <View style={horizontal ? rowStyles.columnFooter : rowStyles.footer}>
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
          const [idle, marked] = horizontal
            ? [rowStyles.columnItem, rowStyles.pressedColumnItem]
            : [rowStyles.item, rowStyles.pressedItem];
          return (
            <Pressable
              onPress={() => press(key, label)}
              accessibilityLabel={label}
              style={pressed > 0 ? marked : idle}
              hoverStyle={rowStyles.itemHover}
              pressedStyle={rowStyles.itemPressed}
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
