import {
  createElement,
  type ReactNode,
  type Ref,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { useColorScheme } from "./appearance.js";
import { AppKitColor } from "./appkit-palette.js";
import { List, type ListHandle, type ListSelectionProps } from "./list.js";
import { MAX_SPLIT_PANES, type Table as TableDeclaration } from "./protocol.js";
import type { HostProps } from "./shadow-tree.js";
import {
  RuledSplitView,
  type SplitPaneState,
  SplitView,
  type SplitViewHandle,
} from "./split-view.js";
import {
  MAX_LAYOUT_POINTS,
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** One column. `key` is its identity for widths, sort and React keys. */
export interface TableColumn<T> {
  /** Nonempty and unique among the table's columns. */
  key: string;
  /** Header title; also the header button's accessible name. */
  title: string;
  /** Initial width in points, default 100 (AppKit); read when the column first mounts. */
  width?: number;
  /** Points, default 10 (AppKit). */
  minWidth?: number;
  /** Points, at least `minWidth`; absent means unbounded. */
  maxWidth?: number;
  /** Defaults to true; false fixes the column at `width`, against drags and resizes. */
  resizable?: boolean;
  /** Header title and default cell alignment; defaults to `"start"`. */
  align?: "start" | "center" | "end";
  /**
   * Sortable columns respond to header presses while the table has
   * `sortDescriptors` and `onSortDescriptorsChange`. The value is the direction a
   * first press sorts in: `true` means ascending.
   */
  sortable?: boolean | { ascending: boolean };
  /** Renders the content of this column's cell in one row. */
  renderCell: (info: TableCellInfo<T>) => ReactNode;
}

/** What `renderCell` receives. */
export interface TableCellInfo<T> {
  item: T;
  index: number;
  /** Mirrors native, at most one commit late; reading it subscribes the row. */
  readonly selected: boolean;
}

/** One sort key: the column and its direction. The first descriptor is the primary one. */
export interface SortDescriptor {
  column: string;
  ascending: boolean;
}

/**
 * A native table: a header whose dividers resize columns natively, also while JS is
 * busy, over a windowed List of rows. Cells align to the header natively.
 *
 * Every Table has AppKit's inset style (macOS 11+), its only style: header and rows
 * sit 10 points in from both sides while the rule under the header and the body's
 * scroller reach the table's edges, and 5 points of space above the first row
 * scroll away with the rows. Like NSTableView, the Table paints its own background
 * (AppKit's `controlBackgroundColor`) and `TableText` its own ink, so both stay
 * readable in Dark appearance.
 */
export interface TableProps<T>
  extends ListSelectionProps<{ item: T; index: number }> {
  data: readonly T[];
  keyExtractor: (item: T, index: number) => string;
  /** At most 256 columns, in display order. */
  columns: readonly TableColumn<T>[];
  /** Fixed row height in points; defaults to 24 (AppKit inset style). */
  itemExtent?: number;
  /**
   * Controlled; Table never sorts `data`. Absent means no indicator and inert
   * headers. A header press only calls `onSortDescriptorsChange`: nothing changes
   * on screen until the app passes new descriptors and sorted data back.
   */
  sortDescriptors?: readonly SortDescriptor[];
  /**
   * Called with AppKit's next descriptors: pressing the primary column flips it;
   * another column moves to the front with its last direction, or its `sortable`
   * direction if it has none.
   */
  onSortDescriptorsChange?: (
    next: readonly SortDescriptor[],
    info: { column: string },
  ) => void;
  /** Persisted widths by column key, read when each column first mounts. */
  defaultColumnWidths?: Readonly<Record<string, number>>;
  /** Native snapshots; `active` is false on a drag's final snapshot: persist then. */
  onColumnWidthsChange?: (
    widths: Readonly<Record<string, number>>,
    info: { active: boolean },
  ) => void;
  /** Which columns absorb container resizes: AppKit's default `"lastColumn"`, or `"uniform"`. */
  columnResizing?: "lastColumn" | "uniform";
  /** Native alternating row backgrounds. */
  alternatingRowBackgrounds?: boolean;
  /**
   * Header height in points including the 1-point rule under it, default 28
   * (AppKit); 0 hides the header, its dividers and the rule. A value between 0
   * and 1 leaves the rule alone.
   */
  headerHeight?: number;
  /** Mount only the requested reservoir of rows; defaults to true. Fixed at mount. */
  windowed?: boolean;
  /** Initial mounted row count in windowed mode; defaults to 10. */
  initialNumToRender?: number;
  /** Accessible name of the native list of rows; required. */
  accessibilityLabel: string;
  /**
   * Container style; give the Table a height or flex. Its direction is a column.
   * Its left and right padding are always 0: the 10-point inset belongs to the
   * header and the body, so the rule and the scroller reach the table's edges.
   * `backgroundColor` replaces the Table's own background.
   */
  style?: StyleInput<ViewStyle>;
  /** Hides the table and its descendants without unmounting them. */
  hidden?: boolean;
  ref?: Ref<TableHandle>;
}

/** List scrolling plus column width commands; do not call them during render. */
export interface TableHandle extends ListHandle {
  /** One `set_split_pane` request in the next batch; native clamps it at layout. */
  setColumnWidth(key: string, width: number): void;
}

/** What `TableText` takes. */
export interface TableTextProps {
  children: string;
  /** Merged over the 13 pt default and its appearance-aware ink; `color` wins. */
  style?: StyleInput<TextStyle>;
}

/**
 * Colours measured on NSTableView (TB-0, macOS 26.5) as RGBA hex. Header dividers
 * and the rule under the header differ in Dark, so each has its own entry.
 * `background` is `controlBackgroundColor` (Dark: RGB 30 under the header and
 * unstriped rows, TB-8) and `ink` is `labelColor`, 85% black or white: cell text
 * measured RGB 39 over white and RGB 221 over RGB 30 (TB-8).
 */
const TABLE_COLORS = {
  light: {
    divider: "#00000019",
    rule: "#00000019",
    pressed: "#0000000d",
    title: "#000000d8",
    indicator: "#7f7f7f",
    background: "#ffffff",
    ink: "#000000d8",
  },
  dark: {
    divider: "#ffffff29",
    rule: "#ffffff1d",
    pressed: AppKitColor.CONTROL_FILL_DARK,
    title: "#ffffff",
    indicator: "#9e9e9e",
    background: AppKitColor.BACKGROUND_DARK,
    ink: AppKitColor.LABEL_DARK,
  },
} as const;

/**
 * Every TableText and header title stays on one line and truncates natively at the
 * column's width.
 */
const TABLE_TEXT_LINE_PROPS = { numberOfLines: 1 };

const DEFAULT_ITEM_EXTENT = 24;

const DEFAULT_HEADER_HEIGHT = 28;

/** The rule under the header, counted in `headerHeight` as AppKit counts it. */
const RULE_HEIGHT = 1;

const DEFAULT_COLUMN_WIDTH = 100;

const DEFAULT_MIN_WIDTH = 10;

/** Header separator inset at both ends, in points, as AppKit draws it. */
const HEADER_DIVIDER_INSET = 6;

/**
 * AppKit's inset style (TB-4, measured on macOS 26.5): 10-point side gutters for the
 * header and rows alike, and 5 points above row 0 inside the scrolled content. The
 * gutters are header and body padding, not container padding, so the body's
 * viewport, and with it the native scroller, spans the table (TB-8). Stripes and
 * the selection fill follow the row boxes, which list padding insets.
 */
const INSET_GUTTER = 10;

const INSET_TOP = 5;

/** SplitView's default holding priority; the last column holds one less. */
const HOLDING_PRIORITY = 250;

const ASCENDING_INDICATOR = "▲";

const DESCENDING_INDICATOR = "▼";

const styles = StyleSheet.create({
  container: { flexDirection: "column", overflow: "hidden" },
  // Side-specific keys, applied after the app's style, so no app padding moves
  // the rule or the scroller in from the table's edges.
  edges: { paddingLeft: 0, paddingRight: 0 },
  header: {
    flexShrink: 0,
    paddingLeft: INSET_GUTTER,
    paddingRight: INSET_GUTTER,
  },
  // List padding is scrolled content: the top inset scrolls away, and rows,
  // and so stripes, start below it and between the side gutters.
  body: {
    flexGrow: 1,
    flexShrink: 1,
    flexBasis: 0,
    minHeight: 0,
    paddingTop: INSET_TOP,
    paddingLeft: INSET_GUTTER,
    paddingRight: INSET_GUTTER,
  },
  headerCell: {
    flexGrow: 1,
    flexDirection: "row",
    alignItems: "center",
    paddingHorizontal: 8,
    gap: 4,
  },
});

const textStyles = StyleSheet.create({
  primary: { fontWeight: "semibold" },
  indicator: { flexShrink: 0, fontSize: 9 },
  // No min-content floor, so a narrowing column constrains the line.
  text: { fontSize: 13, minWidth: 0 },
  selected: { color: "#ffffff" },
});

function schemeStyles(colors: (typeof TABLE_COLORS)["light" | "dark"]) {
  return StyleSheet.create({
    // The container has no side padding, so the rule spans the table.
    rule: {
      height: RULE_HEIGHT,
      flexShrink: 0,
      backgroundColor: colors.rule,
    },
    background: { backgroundColor: colors.background },
    pressed: { backgroundColor: colors.pressed },
    title: { color: colors.title },
    indicator: { color: colors.indicator },
    ink: { color: colors.ink },
  });
}

const SCHEMES = {
  light: /* @__PURE__ */ schemeStyles(TABLE_COLORS.light),
  dark: /* @__PURE__ */ schemeStyles(TABLE_COLORS.dark),
};

/** Cell and header title styles of one alignment, registered once. */
function alignedStyles(align: "start" | "center" | "end") {
  const { cell, title } = StyleSheet.create({
    cell: {
      overflow: "hidden",
      paddingHorizontal: 8,
      justifyContent: "center",
      alignItems:
        align === "start"
          ? "flex-start"
          : align === "end"
            ? "flex-end"
            : "center",
    },
    // NSTableHeaderCell cuts its title to the column with a tail ellipsis: one line
    // with no min-content floor, so the title takes the cell's shortfall and the sort
    // indicator, which never shrinks, keeps its width.
    title: {
      flexGrow: 1,
      flexShrink: 1,
      minWidth: 0,
      fontSize: 11,
      textAlign: align,
    },
  });
  return { cell, title };
}

const ALIGNED = {
  start: /* @__PURE__ */ alignedStyles("start"),
  center: /* @__PURE__ */ alignedStyles("center"),
  end: /* @__PURE__ */ alignedStyles("end"),
};

function fail(message: string): never {
  throw new TypeError(`Table ${message}`);
}

/** A width in points; `undefined` passes through only when `optional`. */
function width(value: unknown, name: string): number;
function width(
  value: unknown,
  name: string,
  optional: true,
): number | undefined;
function width(
  value: unknown,
  name: string,
  optional?: true,
): number | undefined {
  if (value === undefined && optional) return undefined;
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    value < 0 ||
    value > MAX_LAYOUT_POINTS
  )
    fail(
      `${name} must be a finite number from 0 to ${MAX_LAYOUT_POINTS} points`,
    );
  // -0 would otherwise reach the wire as 0 in one field and -0 in a comparison.
  return value === 0 ? 0 : value;
}

function prototypeDirection(
  column: Pick<TableColumn<unknown>, "key" | "sortable">,
): boolean | null {
  const sortable = column.sortable;
  if (sortable === undefined || sortable === false) return null;
  if (sortable === true) return true;
  if (typeof sortable?.ascending === "boolean") return sortable.ascending;
  return fail(
    `column "${column.key}" sortable must be boolean or { ascending }`,
  );
}

/** A column checked once per render, with its wire geometry resolved. */
interface CheckedColumn<T> {
  column: TableColumn<T>;
  align: "start" | "center" | "end";
  /** The first press's direction, or null when the column is not sortable. */
  prototype: boolean | null;
  minimum: number;
  maximum: number | undefined;
  initial: number;
}

function checkColumns<T>(
  columns: readonly TableColumn<T>[],
  defaults: Readonly<Record<string, number>> | undefined,
): CheckedColumn<T>[] {
  if (columns.length > MAX_SPLIT_PANES)
    fail(`takes at most ${MAX_SPLIT_PANES} columns`);
  const keys = new Set<string>();
  return columns.map((value) => {
    const key: unknown = value.key;
    if (typeof key !== "string" || key === "")
      fail("column key must be a nonempty string");
    if (keys.has(key)) fail(`column key "${key}" is duplicated`);
    keys.add(key);
    // Types already require these; development builds name the mistake.
    if (
      process.env.NODE_ENV !== "production" &&
      (typeof value.title !== "string" ||
        typeof value.renderCell !== "function")
    )
      fail(`column "${key}" needs a string title and a renderCell function`);
    const align = value.align ?? "start";
    if (!Object.hasOwn(ALIGNED, align))
      fail(`column "${key}" align must be "start", "center" or "end"`);
    const resizable = value.resizable !== false;
    const declared = width(value.width, `column "${key}" width`, true);
    const minimum = width(value.minWidth, `column "${key}" minWidth`, true);
    const maximum = width(value.maxWidth, `column "${key}" maxWidth`, true);
    if (maximum !== undefined && minimum !== undefined && maximum < minimum)
      fail(`column "${key}" maxWidth must be at least minWidth`);
    // Own keys only: a column named "toString" has no inherited width.
    const persisted = width(
      defaults !== undefined && Object.hasOwn(defaults, key)
        ? defaults[key]
        : undefined,
      `defaultColumnWidths["${key}"]`,
      true,
    );
    const prototype = prototypeDirection(value);
    if (!resizable) {
      const fixed = declared ?? DEFAULT_COLUMN_WIDTH;
      return {
        column: value,
        align,
        prototype,
        minimum: fixed,
        maximum: fixed,
        initial: fixed,
      };
    }
    return {
      column: value,
      align,
      prototype,
      // The AppKit default minimum never exceeds a smaller declared maximum.
      minimum:
        minimum ?? Math.min(DEFAULT_MIN_WIDTH, maximum ?? DEFAULT_MIN_WIDTH),
      maximum,
      initial: persisted ?? declared ?? DEFAULT_COLUMN_WIDTH,
    };
  });
}

/** Types already require the shape; development builds name the mistake. */
function checkDescriptors(value: readonly SortDescriptor[]): void {
  if (
    process.env.NODE_ENV !== "production" &&
    (!Array.isArray(value) ||
      value.some(
        (descriptor: unknown) =>
          typeof Reflect.get(Object(descriptor), "column") !== "string" ||
          typeof Reflect.get(Object(descriptor), "ascending") !== "boolean",
      ))
  )
    fail("sortDescriptors must be { column, ascending } objects");
}

/**
 * AppKit's header-click rule (probed on macOS 26.5): pressing the primary column
 * flips it; any other column moves to the front with its last direction, or with
 * `prototype` if it has none. Keeps one descriptor per column, drops descriptors
 * naming no current column, and so never returns more descriptors than columns.
 */
export function nextSortDescriptors(
  current: readonly SortDescriptor[],
  columns: ReadonlySet<string>,
  column: string,
  prototype: boolean,
): SortDescriptor[] {
  const primary = current[0];
  const ascending =
    primary?.column === column
      ? !primary.ascending
      : (current.find((descriptor) => descriptor.column === column)
          ?.ascending ?? prototype);
  const next: SortDescriptor[] = [{ column, ascending }];
  const seen = new Set([column]);
  for (const descriptor of current) {
    if (seen.has(descriptor.column) || !columns.has(descriptor.column))
      continue;
    seen.add(descriptor.column);
    next.push({ column: descriptor.column, ascending: descriptor.ascending });
  }
  return next;
}

/** Renders `data` as rows of cells under a native, resizable header. */
export function Table<T>(props: TableProps<T>): ReactNode {
  if (typeof props.accessibilityLabel !== "string")
    fail("requires accessibilityLabel");
  const columns = checkColumns<T>(props.columns, props.defaultColumnWidths);
  const descriptors = props.sortDescriptors;
  if (descriptors !== undefined) checkDescriptors(descriptors);
  const resizing = props.columnResizing ?? "lastColumn";
  if (resizing !== "lastColumn" && resizing !== "uniform")
    fail('columnResizing must be "lastColumn" or "uniform"');
  const headerHeight =
    width(props.headerHeight, "headerHeight", true) ?? DEFAULT_HEADER_HEIGHT;
  const [windowed] = useState(props.windowed ?? true);
  if (windowed !== (props.windowed ?? true)) fail("windowed is fixed at mount");
  const palette = useColorScheme() === "dark" ? "dark" : "light";
  const scheme = SCHEMES[palette];
  const listRef = useRef<ListHandle>(null);
  const splitRef = useRef<SplitViewHandle>(null);
  useImperativeHandle(props.ref, () => {
    // Children attach their refs before a parent's imperative handle exists.
    const list = (): ListHandle => {
      const current = listRef.current;
      if (current === null) throw new Error("Table body is not mounted");
      return current;
    };
    return {
      scrollToIndex: (params) => list().scrollToIndex(params),
      scrollToOffset: (params) => list().scrollToOffset(params),
      scrollToEnd: (params) => list().scrollToEnd(params),
      setColumnWidth(key, size) {
        const checked = width(size, "column width");
        const split = splitRef.current;
        if (split === null) throw new Error("Table header is not mounted");
        split.setPaneSize(key, checked);
      },
    };
  }, []);

  const { onSortDescriptorsChange, onColumnWidthsChange } = props;
  const primary = descriptors?.[0];
  const keys = new Set(columns.map((checked) => checked.column.key));
  const last = columns.length - 1;
  const panes = columns.map((checked, position) => {
    const { column, align, prototype } = checked;
    const sorted = primary?.column === column.key ? primary : undefined;
    const press =
      prototype !== null &&
      descriptors !== undefined &&
      onSortDescriptorsChange !== undefined
        ? () =>
            onSortDescriptorsChange(
              nextSortDescriptors(descriptors, keys, column.key, prototype),
              { column: column.key },
            )
        : undefined;
    const title = createElement(
      "Text",
      {
        ...TABLE_TEXT_LINE_PROPS,
        style: [
          ALIGNED[align].title,
          scheme.title,
          sorted !== undefined && textStyles.primary,
        ],
      },
      column.title,
    );
    const indicator =
      sorted === undefined
        ? null
        : createElement(
            "Text",
            {
              style: [textStyles.indicator, scheme.indicator],
              accessibilityElementsHidden: true,
            },
            sorted.ascending ? ASCENDING_INDICATOR : DESCENDING_INDICATOR,
          );
    const cell: HostProps = {
      style: styles.headerCell,
      focusable: false,
      accessibilityRole: "button",
      accessibilityLabel: column.title,
    };
    if (sorted !== undefined)
      cell.accessibilityHint = sorted.ascending
        ? "Sorted ascending"
        : "Sorted descending";
    if (press !== undefined) {
      cell.onPress = press;
      cell.pressedStyle = scheme.pressed;
    }
    return createElement(
      SplitView.Pane,
      {
        key: column.key,
        id: column.key,
        defaultSize: checked.initial,
        minSize: checked.minimum,
        ...(checked.maximum === undefined ? {} : { maxSize: checked.maximum }),
        ...(resizing === "lastColumn" && position === last
          ? { holdingPriority: HOLDING_PRIORITY - 1 }
          : {}),
      },
      createElement("View", cell, title, indicator),
    );
  });
  const header = createElement(
    RuledSplitView,
    {
      ref: splitRef,
      // AppKit's column resize trades with the last column, and its header
      // separators stop 6 points short of the header's top and bottom (TB-0).
      drag: "last",
      dividerInset: HEADER_DIVIDER_INSET,
      dividerThickness: 1,
      dividerColor: TABLE_COLORS[palette].divider,
      // The header and the rule under it share `headerHeight`, as in AppKit.
      style: [
        styles.header,
        { height: Math.max(headerHeight - RULE_HEIGHT, 0) },
      ],
      ...(onColumnWidthsChange === undefined
        ? {}
        : {
            onPanesChange: (
              states: Record<string, SplitPaneState>,
              info: { active: boolean },
            ) => {
              const widths: Record<string, number> = {};
              for (const [key, state] of Object.entries(states))
                widths[key] = state.size;
              onColumnWidthsChange(widths, info);
            },
          }),
    },
    panes,
  );
  const rule =
    headerHeight === 0 ? null : createElement("View", { style: scheme.rule });
  const body = List<T>({
    ref: listRef,
    data: props.data,
    keyExtractor: props.keyExtractor,
    itemExtent: props.itemExtent ?? DEFAULT_ITEM_EXTENT,
    windowed,
    accessibilityLabel: props.accessibilityLabel,
    style: styles.body,
    ...(props.initialNumToRender === undefined
      ? {}
      : { initialNumToRender: props.initialNumToRender }),
    ...(props.selectionMode === undefined
      ? {}
      : { selectionMode: props.selectionMode }),
    ...(props.selection === undefined ? {} : { selection: props.selection }),
    ...(props.defaultSelection === undefined
      ? {}
      : { defaultSelection: props.defaultSelection }),
    ...(props.onSelectionChange === undefined
      ? {}
      : { onSelectionChange: props.onSelectionChange }),
    ...(props.allowsEmptySelection === undefined
      ? {}
      : { allowsEmptySelection: props.allowsEmptySelection }),
    ...(props.selectionHighlight === undefined
      ? {}
      : { selectionHighlight: props.selectionHighlight }),
    ...(props.onRowAction === undefined
      ? {}
      : { onRowAction: props.onRowAction }),
    // Native places each cell under its header pane; JS owns padding and alignment.
    renderItem: (info) =>
      columns.map(({ column, align }, position) =>
        createElement(
          "View",
          {
            key: column.key,
            tableCell: { column: position },
            style: ALIGNED[align].cell,
          },
          column.renderCell({
            item: info.item,
            index: info.index,
            // Forwarded lazily: only rows that read it re-render on selection.
            get selected() {
              return info.selected;
            },
          }),
        ),
      ),
  });
  const table: TableDeclaration = props.alternatingRowBackgrounds
    ? { alternating: true }
    : {};
  const container: HostProps = {
    table,
    style: [styles.container, scheme.background, props.style, styles.edges],
  };
  if (props.hidden !== undefined) container.hidden = props.hidden;
  // Positional children: the header, the rule and the body never reorder.
  return createElement("View", container, header, rule, body);
}

/**
 * The default cell content: one 13 pt line in AppKit's label ink for the current
 * appearance, white in an emphasized selected row.
 */
export function TableText(props: TableTextProps): ReactNode {
  const scheme = SCHEMES[useColorScheme() === "dark" ? "dark" : "light"];
  return createElement(
    "Text",
    {
      ...TABLE_TEXT_LINE_PROPS,
      style: [textStyles.text, scheme.ink, props.style],
      selectedStyle: textStyles.selected,
    },
    props.children,
  );
}
