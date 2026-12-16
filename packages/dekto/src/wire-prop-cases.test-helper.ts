import type {
  Accessibility,
  AccessibilityState,
  AccessibilityValue,
  Chevron,
  Color,
  ColorValue,
  Combobox,
  FocusGroup,
  ImageSource,
  Kind,
  Layer,
  LeafNodeProps,
  ListConfig,
  ListRowMetadata,
  Multiline,
  Op,
  OutlineRow,
  PopoverLayer,
  SelectionConfig,
  Split,
  SplitPane,
  Table,
  TableCell,
  Toolbar,
} from "./protocol.js";
import { kind as kindSchema } from "./protocol.schema.js";
import { compile } from "./realm.test-helper.js";

/**
 * One case per (kind, key) pair the create schemas declare: the host props that declare
 * it, the values it changes between and what that sends. tsc keeps the table complete.
 * Dev-only: nothing in the package entry reaches this file.
 */

const ENTRY = `import React from 'react';
import {createRoot} from './src/index.ts';
const root = createRoot(0);
globalThis.api = {render(type, props) { root.render(React.createElement(type, props)); }};`;

/** The development bundle tests use, and the minified production one apps ship. */
export const BUNDLES = [
  { mode: "development", script: await compile(ENTRY) },
  {
    mode: "production",
    script: await compile(ENTRY, { production: true, minify: true }),
  },
];

export type HostProps = Readonly<Record<string, unknown>>;

/** A change of one wire prop from `from` to `to`, run in a realm of its own. */
export interface Variant {
  readonly from: HostProps;
  readonly to: HostProps;
}

/** What removing a patched prop sends. */
type Removal =
  /** One patch of the key alone: `removed`, or `"reset"` when omitted. */
  | { readonly removed?: unknown }
  /** The prop cannot be removed, for the reason given. */
  | { readonly unremovable: string };

/** What changing a wire prop alone sends, after a create that carries it. */
type Outcome =
  /**
   * One patch of that key alone on a change (to `changed`, and in every variant), on
   * changing back, and on removal and declaring it again as `Removal` says. Each
   * patch sets what a create of the same props declares.
   */
  | ({
      readonly sends: "patch";
      readonly changed?: HostProps;
      readonly variants?: readonly Variant[];
    } & Removal)
  /** A controlled value: a change is one request op of this kind, never a patch. */
  | {
      readonly sends: Extract<
        Op["op"],
        "set_input_state" | "set_slider_value" | "set_stepper_value"
      >;
      readonly changed: HostProps;
    }
  /**
   * The emitter derives the flag from another wire key: declared it is true, and a change
   * patches both keys at once, this one to false, and back.
   */
  | {
      readonly sends: "derived";
      readonly from: string;
      readonly changed: HostProps;
    }
  /** A change sends nothing, for the reason given. */
  | {
      readonly sends: "nothing";
      readonly changed: HostProps;
      readonly why: string;
    };

export type WireCase = {
  /** Host props that declare the key. */
  readonly declared: HostProps;
  /** Host props every render of this case carries. */
  readonly always?: HostProps;
  /** The host type when it is not the kind's own. */
  readonly type?: string;
} & Outcome;

/** Every key of every member of a union. */
type KeysOfUnion<Union> = Union extends unknown ? keyof Union : never;

/** A change for every field of `Declaration`, each differing from a base in that field. */
type FieldChanges<Declaration> = {
  readonly [Field in KeysOfUnion<Declaration>]-?: Declaration;
};

/**
 * One variant per field of a compound declaration: `prop` goes from `wrap(base)` to
 * `wrap(change)`. tsc demands a change for every field the declaration type has.
 */
function eachField<Declaration>(
  prop: string,
  base: Declaration,
  changes: FieldChanges<Declaration>,
  wrap: (declaration: Declaration) => unknown = (declaration) => declaration,
): Variant[] {
  return Object.values<Declaration>(changes).map((change) => ({
    from: { [prop]: wrap(base) },
    to: { [prop]: wrap(change) },
  }));
}

/** A compound prop declared as `base`, then changed one field at a time. */
function compound<Declaration>(
  prop: string,
  base: Declaration,
  changes: FieldChanges<Declaration>,
): WireCase {
  return {
    declared: { [prop]: base },
    sends: "patch",
    variants: eachField(prop, base, changes),
  };
}

export const press = () => {};
const translucent = { opacity: 0.5 };
const fainter = { opacity: 0.25 };

/** Variants of one field each, from the first host style to the second, in `prop`. */
const fieldVariants = (
  prop: string,
  pairs: readonly (readonly [HostProps, HostProps])[],
): Variant[] =>
  pairs.map(([from, to]) => ({ from: { [prop]: from }, to: { [prop]: to } }));

/**
 * A style overlay: declared, changed and reset like any other style. A margin edge going
 * between points and `"auto"` (v60) patches the overlay alone, as any field change does,
 * and so does each of `extra`. So does one border side or corner (v63), equal sides
 * becoming unequal, and the border style.
 */
const overlay = (prop: string, extra: readonly Variant[] = []): WireCase => ({
  declared: { [prop]: translucent },
  sends: "patch",
  changed: { [prop]: fainter },
  variants: [
    ...fieldVariants(prop, [
      [{ marginLeft: 8 }, { marginLeft: "auto" }],
      [{ margin: "auto" }, { marginTop: 0, margin: "auto" }],
      [{ borderBottomWidth: 1 }, { borderBottomWidth: 2 }],
      [{ borderWidth: 1 }, { borderWidth: 1, borderEndWidth: 2 }],
      [{ borderTopLeftRadius: 4 }, { borderTopStartRadius: 6 }],
      [{ borderRadius: 4 }, { borderRadius: 4, borderBottomRightRadius: 0 }],
      [{ borderStyle: "dashed" }, { borderStyle: "solid" }],
    ]),
    ...extra,
  ],
});

/**
 * Each shadow key (v64) changing alone patches the style alone, the opacity going to
 * zero included: a base style then sends no shadow, an overlay a transparent one.
 */
const shadowVariants: readonly (readonly [HostProps, HostProps])[] = [
  [{ shadowOpacity: 0.3 }, { shadowOpacity: 0.5 }],
  // Beside a field that stays, so a base style left without a shadow still sets one.
  [
    { opacity: 0.5, shadowOpacity: 0.3 },
    { opacity: 0.5, shadowOpacity: 0 },
  ],
  [
    { shadowOpacity: 0.3, shadowRadius: 3 },
    { shadowOpacity: 0.3, shadowRadius: 6 },
  ],
  [{ shadowOpacity: 0.3 }, { shadowOpacity: 0.3, shadowColor: "#f00" }],
  [
    { shadowOpacity: 0.3 },
    { shadowOpacity: 0.3, shadowOffset: { width: 1, height: 1 } },
  ],
];

/** A View or Image style overlay, which takes shadows (v64). */
const shadowOverlay = (prop: string): WireCase =>
  overlay(prop, fieldVariants(prop, shadowVariants));

/**
 * `fontVariant` (v62) changing alone patches a Text or TextInput overlay alone: from
 * `"proportional-nums"` to tabular, and back through an empty list, which is a
 * declaration too and sends proportional.
 */
const variants: readonly (readonly [HostProps, HostProps])[] = [
  [{ fontVariant: ["proportional-nums"] }, { fontVariant: ["tabular-nums"] }],
  [{ fontVariant: ["tabular-nums"] }, { fontVariant: [] }],
];

/**
 * A Text style overlay: `fontStyle` and each decoration key (v61) changing alone, a
 * nested span's `"none"` included, patch the overlay alone. A `textDecorationStyle`
 * beside a changed colour sends the colour only.
 */
const textOverlay = (prop: string): WireCase =>
  overlay(
    prop,
    fieldVariants(prop, [
      ...variants,
      ...shadowVariants,
      [{ fontStyle: "normal" }, { fontStyle: "italic" }],
      [{ textDecorationLine: "underline" }, { textDecorationLine: "none" }],
      [
        { textDecorationLine: "line-through" },
        { textDecorationLine: "underline line-through" },
      ],
      [
        { textDecorationColor: "#000" },
        { textDecorationColor: "#fff", textDecorationStyle: "solid" },
      ],
    ]),
  );

/** A TextInput style overlay: `fontStyle` changing alone patches it (v61). */
const inputOverlay = (prop: string): WireCase =>
  overlay(
    prop,
    fieldVariants(prop, [
      ...variants,
      [{ fontStyle: "italic" }, { fontStyle: "normal" }],
    ]),
  );

/** A flag the emitter always sends as a boolean, so removal patches `false`. */
const flag = (prop: string, value: unknown = press): WireCase => ({
  declared: { [prop]: value },
  sends: "patch",
  removed: { set: false },
});

/** A numeric control field inside the `slider` or `stepper` declaration. */
const field = (
  control: "slider" | "stepper",
  name: string,
  declared: unknown,
  changed: unknown,
): WireCase => ({
  declared: { [control]: { [name]: declared } },
  sends: "patch",
  changed: { [control]: { [name]: changed } },
});

const slider = (name: string, declared: unknown, changed: unknown) =>
  field("slider", name, declared, changed);

const stepper = (name: string, declared: unknown, changed: unknown) =>
  field("stepper", name, declared, changed);

/** Host props for every field of an accessibility declaration part, each changed alone. */
type AccessibilityChanges<Part> = {
  readonly [Field in keyof Part]-?: HostProps;
};

/** One variant from `from` to each of `changes`. */
const hostVariants = (
  from: HostProps,
  changes: Readonly<Record<string, HostProps>>,
): Variant[] => Object.values(changes).map((to) => ({ from, to }));

const LABELLED = { accessibilityLabel: "a" };
const RANGE: AccessibilityValue = { text: "v", now: 1, min: 0, max: 2 };
const valued = (value: AccessibilityValue) => ({
  ...LABELLED,
  accessibilityValue: value,
});
const VALUED = valued(RANGE);
// A declared state, so each state field is compared, not the state's presence.
const STATE: AccessibilityState = { selected: false };
const stated = (state: AccessibilityState) => ({
  ...LABELLED,
  accessibilityState: state,
});
const STATED = stated(STATE);

// Every leaf kind but Stepper carries `press`; Stepper's schema omits it.
const LEAF_WITHOUT_PRESS = {
  style: overlay("style"),
  hover_style: overlay("hoverStyle"),
  focus_style: overlay("focusStyle"),
  pressed_style: overlay("pressedStyle"),
  focusable: {
    declared: { focusable: true },
    sends: "patch",
    changed: { focusable: "keyboard" },
    removed: { set: false },
  },
  hidden: flag("hidden", true),
  accessibility: {
    declared: LABELLED,
    sends: "patch",
    changed: { accessibilityLabel: "b" },
    variants: [
      ...hostVariants(LABELLED, {
        live: { ...LABELLED, accessibilityLiveRegion: "polite" },
        role: { ...LABELLED, accessibilityRole: "button" },
        label: { accessibilityLabel: "b" },
        hint: { ...LABELLED, accessibilityHint: "h" },
        tooltip: { ...LABELLED, tooltip: "t" },
        value: { ...LABELLED, accessibilityValue: { text: "v" } },
        hidden: { ...LABELLED, accessibilityElementsHidden: true },
        state: { ...LABELLED, accessibilityState: { selected: true } },
      } satisfies AccessibilityChanges<Accessibility>),
      ...hostVariants(VALUED, {
        text: valued({ ...RANGE, text: "w" }),
        now: valued({ ...RANGE, now: 2 }),
        min: valued({ ...RANGE, min: 1 }),
        max: valued({ ...RANGE, max: 3 }),
      } satisfies AccessibilityChanges<AccessibilityValue>),
      ...hostVariants(STATED, {
        disabled: stated({ ...STATE, disabled: true }),
        selected: stated({ selected: true }),
        checked: stated({ ...STATE, checked: true }),
        expanded: stated({ ...STATE, expanded: true }),
        busy: stated({ ...STATE, busy: true }),
      } satisfies AccessibilityChanges<AccessibilityState>),
    ],
  },
} satisfies {
  readonly [Key in Exclude<keyof LeafNodeProps, "press">]-?: WireCase;
};

const LEAF = {
  ...LEAF_WITHOUT_PRESS,
  press: flag("onPress"),
} satisfies { readonly [Key in keyof LeafNodeProps]-?: WireCase };

/**
 * TextInput, Slider and Stepper create focusable when `focusable` is absent, so these
 * kinds declare false to show the create sends the declared value, and removal sends true.
 */
const DEFAULT_FOCUSABLE: WireCase = {
  declared: { focusable: false },
  sends: "patch",
  changed: { focusable: true },
  removed: { set: true },
  variants: [
    { from: { focusable: false }, to: { focusable: "keyboard" } },
    { from: { focusable: true }, to: { focusable: "keyboard" } },
  ],
};

const black: Color = [0, 0, 0, 255];
const white: Color = [255, 255, 255, 255];
/** Black in Light, white in Dark. */
const BLACK_OR_WHITE: ColorValue = [0, 0, 0, 255, 255, 255, 255, 255];

const IMAGE_SOURCE = { source: { bundle: "a.png" } };

const SELECTION: SelectionConfig = { mode: "single" };
const HEADER: ListRowMetadata = { index: 0, kind: "header" };
const LIST: ListConfig = {
  axis: "vertical",
  item_extent: 20,
  selection: SELECTION,
  row_metadata: [HEADER],
};
const ESTIMATED: ListConfig = {
  axis: "vertical",
  estimated_item_extent: 20,
  selection: SELECTION,
  row_metadata: [HEADER],
};
// The schema allows `expanded` only on an expandable row.
const OUTLINE_ROW: OutlineRow = {
  level: 1,
  expandable: true,
  expanded: false,
};
const MULTILINE: Multiline = { max_lines: 3 };
type ModalLayer = Extract<Layer, { modal: unknown }>["modal"];
type SheetLayer = Extract<Layer, { sheet: unknown }>["sheet"];
const MODAL: ModalLayer = { open: true };
const POPOVER: PopoverLayer = { anchor: { point: [0, 0] } };

const popover = (declaration: PopoverLayer) => ({ popover: declaration });

const popoverVariant = (from: PopoverLayer, to: PopoverLayer): Variant => ({
  from: { layer: popover(from) },
  to: { layer: popover(to) },
});

/** One variant per layer kind, each changing fields within that kind. */
const LAYER_VARIANTS: {
  readonly [Key in KeysOfUnion<Layer>]-?: readonly Variant[];
} = {
  modal: eachField<ModalLayer>(
    "layer",
    MODAL,
    { animation: { ...MODAL, animation: "fade" }, open: { open: false } },
    (modal) => ({ modal }),
  ),
  sheet: eachField<SheetLayer>(
    "layer",
    { open: true },
    { open: { open: false } },
    (sheet) => ({ sheet }),
  ),
  popover: [
    ...eachField<PopoverLayer>(
      "layer",
      POPOVER,
      {
        anchor: { anchor: { point: [1, 0] } },
        side: { ...POPOVER, side: "top" },
        align: { ...POPOVER, align: "end" },
        offset: { ...POPOVER, offset: 4 },
        match_width: { ...POPOVER, match_width: true },
        navigation: { ...POPOVER, navigation: "tab" },
        initial_focus: { ...POPOVER, initial_focus: "checked" },
      },
      popover,
    ),
    // The anchor's other point coordinate, and an anchor by node.
    popoverVariant(POPOVER, { anchor: { point: [0, 1] } }),
    popoverVariant({ anchor: { node: 70_000 } }, { anchor: { node: 70_001 } }),
  ],
};

/** One variant per image source kind, each changing that kind's value. */
const SOURCE_VARIANTS: {
  readonly [Key in KeysOfUnion<ImageSource>]-?: Variant;
} = {
  bundle: {
    from: { source: { bundle: "a" } },
    to: { source: { bundle: "b" } },
  },
  file: { from: { source: { file: "/a" } }, to: { source: { file: "/b" } } },
  data: {
    from: { source: { data: "aGk=" } },
    to: { source: { data: "aG8=" } },
  },
  dropped: { from: { source: { dropped: 1 } }, to: { source: { dropped: 2 } } },
};

/** A wire kind's create declaration, by its tag in `Kind`. */
export type KindProps<Tag extends keyof Kind> = NonNullable<Kind[Tag]>;

/**
 * Keys the wire takes and no host prop declares yet, none today: the emitter sends none
 * of them, so they have no case and are not in `PAIRS`. The unit that emits one takes it
 * out of here, and tsc then demands its case.
 */
export const UNSENT = {} as const satisfies {
  readonly [Tag in Exclude<
    keyof Kind,
    "raw"
  >]?: readonly (keyof KindProps<Tag>)[];
};

/** The keys of kind `Tag` in `UNSENT`. */
type UnsentKey<Tag> = Tag extends keyof typeof UNSENT
  ? (typeof UNSENT)[Tag][number]
  : never;

/**
 * One case per key of every kind's create declaration but the `UNSENT` ones. tsc rejects
 * this table when `Kind` gains a kind or a kind's props gain a key without a case here.
 */
export const CASES: {
  readonly [Tag in Exclude<keyof Kind, "raw">]: {
    readonly [Key in Exclude<keyof KindProps<Tag>, UnsentKey<Tag>>]-?: WireCase;
  };
} = {
  view: {
    ...LEAF,
    style: shadowOverlay("style"),
    hover_style: shadowOverlay("hoverStyle"),
    focus_style: shadowOverlay("focusStyle"),
    pressed_style: shadowOverlay("pressedStyle"),
    inactive_style: shadowOverlay("inactiveStyle"),
    selected_style: shadowOverlay("selectedStyle"),
    context_menu: { declared: { onContextMenu: press }, sends: "patch" },
    window_drag: { declared: { windowDrag: true }, sends: "patch" },
    focus_ring: { declared: { focusRing: true }, sends: "patch" },
    drop: { declared: { onFileDrop: press }, sends: "patch" },
    drop_style: shadowOverlay("dropStyle"),
    focus_group: compound<FocusGroup>(
      "focusGroup",
      {},
      {
        orientation: { orientation: "horizontal" },
        wrap: { wrap: false },
        activation: { activation: "automatic" },
        columns: { orientation: "both", columns: 2 },
      },
    ),
    focus_entry: {
      declared: { focusEntry: 0 },
      sends: "patch",
      changed: { focusEntry: 1 },
    },
    layout_change: flag("onLayout"),
    stick_to_end: flag("stickToEnd", true),
    at_end_change: flag("onAtEndChange"),
    default_action: flag("defaultAction", true),
    scroll: {
      declared: { scroll: "vertical" },
      sends: "patch",
      changed: { scroll: "both" },
    },
    list: {
      declared: { list: LIST },
      sends: "patch",
      variants: [
        ...eachField<ListConfig>("list", LIST, {
          axis: { ...LIST, axis: "horizontal" },
          item_extent: { ...LIST, item_extent: 30 },
          estimated_item_extent: ESTIMATED,
          windowed: { ...LIST, windowed: true },
          reorder: { ...LIST, reorder: true },
          outline: { ...LIST, outline: true },
          stick_to_end: { ...LIST, stick_to_end: true },
          selection: {
            axis: "vertical",
            item_extent: 20,
            row_metadata: [HEADER],
          },
          row_metadata: {
            axis: "vertical",
            item_extent: 20,
            selection: SELECTION,
          },
          overscan: { ...LIST, overscan: 4 },
        }),
        // From an estimated extent to another, so the item extent stays absent.
        {
          from: { list: ESTIMATED },
          to: { list: { ...ESTIMATED, estimated_item_extent: 30 } },
        },
        ...eachField<SelectionConfig>(
          "list",
          SELECTION,
          {
            mode: { mode: "multiple" },
            allow_empty: { ...SELECTION, allow_empty: false },
            highlight: { ...SELECTION, highlight: "none" },
          },
          (selection) => ({ ...LIST, selection }),
        ),
        ...eachField<ListRowMetadata>(
          "list",
          HEADER,
          {
            index: { index: 1, kind: "header" },
            kind: { index: 0, kind: "decoration" },
            sticky: { index: 0, kind: "header", sticky: true },
          },
          (entry) => ({ ...LIST, row_metadata: [entry] }),
        ),
      ],
    },
    split: compound<Split>(
      "split",
      {},
      {
        direction: { direction: "column" },
        thickness: { thickness: 2 },
        divider_color: { divider_color: "separator" },
        split_change: { split_change: true },
        drag: { drag: "last" },
        divider_inset: { divider_inset: 4 },
      },
    ),
    split_pane: compound<SplitPane>(
      "splitPane",
      {},
      {
        min: { min: 10 },
        max: { max: 100 },
        priority: { priority: 100 },
        collapsible: { collapsible: true },
        default_size: { default_size: 50 },
        default_collapsed: { default_collapsed: true },
      },
    ),
    outline_row: compound<OutlineRow>("outlineRow", OUTLINE_ROW, {
      level: { ...OUTLINE_ROW, level: 2 },
      expandable: { ...OUTLINE_ROW, expandable: false },
      expanded: { ...OUTLINE_ROW, expanded: true },
    }),
    table: compound<Table>("table", {}, { alternating: { alternating: true } }),
    table_cell: compound<TableCell>(
      "tableCell",
      { column: 0 },
      { column: { column: 1 } },
    ),
    chevron: compound<Chevron>(
      "chevron",
      { color: black },
      {
        direction: { direction: "up_down", color: black },
        color: { color: "label" },
        inactive_color: { color: black, inactive_color: BLACK_OR_WHITE },
      },
    ),
    toolbar: compound<Toolbar>(
      "toolbar",
      { item: {} },
      {
        bar: { bar: {} },
        item: { item: { priority: "low" } },
        space: { space: {} },
        overflow: { overflow: {} },
      },
    ),
    layer: {
      type: "Layer",
      always: { accessibilityLabel: "Dialog" },
      declared: { layer: { modal: MODAL } },
      sends: "patch",
      variants: Object.values(LAYER_VARIANTS).flat(),
      unremovable:
        "only the Layer host type carries a layer, and React never changes a host type in place",
    },
  },
  text: {
    ...LEAF,
    style: textOverlay("style"),
    hover_style: textOverlay("hoverStyle"),
    focus_style: textOverlay("focusStyle"),
    pressed_style: textOverlay("pressedStyle"),
    inactive_style: textOverlay("inactiveStyle"),
    selected_style: textOverlay("selectedStyle"),
    context_menu: { declared: { onContextMenu: press }, sends: "patch" },
    layout_change: flag("onLayout"),
    selectable: { declared: { selectable: true }, sends: "patch" },
    number_of_lines: {
      declared: { numberOfLines: 1 },
      sends: "patch",
      changed: { numberOfLines: 2 },
    },
    ellipsize_mode: {
      declared: { ellipsizeMode: "head" },
      sends: "patch",
      changed: { ellipsizeMode: "middle" },
    },
  },
  text_input: {
    ...LEAF,
    style: inputOverlay("style"),
    hover_style: inputOverlay("hoverStyle"),
    focus_style: inputOverlay("focusStyle"),
    pressed_style: inputOverlay("pressedStyle"),
    focusable: DEFAULT_FOCUSABLE,
    inactive_style: inputOverlay("inactiveStyle"),
    default_value: {
      declared: { defaultValue: "a" },
      sends: "nothing",
      changed: { defaultValue: "b" },
      why: "an uncontrolled input's text is initial only; core ignores later patches",
    },
    placeholder: {
      declared: { placeholder: "a" },
      sends: "patch",
      changed: { placeholder: "b" },
    },
    editable: {
      declared: { editable: false },
      sends: "patch",
      changed: { editable: true },
    },
    secure: flag("secure", true),
    frame: {
      declared: { style: { fontSize: 13 } },
      sends: "derived",
      from: "style",
      changed: { style: { fontSize: 13, borderWidth: 0 } },
    },
    max_length_utf16: {
      declared: { maxLength: 4 },
      sends: "patch",
      changed: { maxLength: 8 },
    },
    value: {
      declared: { value: "a" },
      sends: "set_input_state",
      changed: { value: "b" },
    },
    change_text: flag("onChangeText"),
    submit: flag("onSubmit"),
    layout_change: flag("onLayout"),
    multiline: {
      declared: { multiline: MULTILINE },
      sends: "patch",
      variants: eachField<Multiline>("multiline", MULTILINE, {
        enter: { ...MULTILINE, enter: "submit" },
        min_lines: { ...MULTILINE, min_lines: 2 },
        max_lines: { max_lines: 4 },
      }),
      unremovable: "an input cannot switch multiline mode without a remount",
    },
    combobox: compound<Combobox>(
      "combobox",
      { list: 70_000 },
      { list: { list: 70_001 }, button: { list: 70_000, button: 70_002 } },
    ),
  },
  image: {
    ...LEAF,
    style: shadowOverlay("style"),
    hover_style: shadowOverlay("hoverStyle"),
    focus_style: shadowOverlay("focusStyle"),
    pressed_style: shadowOverlay("pressedStyle"),
    inactive_style: shadowOverlay("inactiveStyle"),
    source: {
      declared: IMAGE_SOURCE,
      sends: "patch",
      variants: Object.values(SOURCE_VARIANTS),
      unremovable: "every Image declares a source",
    },
    resize_mode: {
      declared: { resizeMode: "cover" },
      sends: "patch",
      changed: { resizeMode: "stretch" },
      removed: { set: "contain" },
    },
    layout_change: flag("onLayout"),
    load_start: flag("onLoadStart"),
    load: flag("onLoad"),
    error: flag("onError"),
  },
  activity_indicator: {
    ...LEAF,
    animating: {
      declared: { animating: false },
      sends: "patch",
      changed: { animating: true },
    },
  },
  slider: {
    ...LEAF,
    focusable: DEFAULT_FOCUSABLE,
    default_value: slider("default_value", 0.25, 0.5),
    value: {
      declared: { slider: { value: 0.25 } },
      sends: "set_slider_value",
      changed: { slider: { value: 0.75 } },
    },
    min: slider("min", -1, -2),
    max: slider("max", 2, 3),
    step: slider("step", 0.1, 0.2),
    disabled: slider("disabled", true, false),
    value_change: slider("value_change", true, false),
    slide: slider("slide", true, false),
    track_color: slider("track_color", black, BLACK_OR_WHITE),
    fill_color: slider("fill_color", black, "accent"),
    thumb_color: slider("thumb_color", black, white),
  },
  stepper: {
    ...LEAF_WITHOUT_PRESS,
    focusable: DEFAULT_FOCUSABLE,
    min: stepper("min", -1, -2),
    max: stepper("max", 10, 20),
    step: stepper("step", 2, 3),
    value: {
      declared: { stepper: { value: 1 } },
      sends: "set_stepper_value",
      changed: { stepper: { value: 2 } },
    },
    default_value: stepper("default_value", 1, 2),
    date: {
      declared: { stepper: { date: { arrows: true } } },
      sends: "nothing",
      changed: { stepper: { date: { arrows: false } } },
      why: "core accepts a set on a date Stepper, but only DatePicker declares date, and a changed display throws until it is remounted (date-picker.test.ts)",
    },
    wraps: stepper("wraps", true, false),
    autorepeat: stepper("autorepeat", true, false),
    disabled: stepper("disabled", true, false),
    value_change: stepper("value_change", true, false),
  },
};

/** The host type that renders each wire kind. */
export const HOST_TYPES: { readonly [Tag in keyof typeof CASES]: string } = {
  view: "View",
  text: "Text",
  text_input: "TextInput",
  image: "Image",
  activity_indicator: "ActivityIndicator",
  slider: "Slider",
  stepper: "Stepper",
};

/** Props every case of a kind carries, unless the case declares them itself. */
export const KIND_ALWAYS: { readonly [Tag in keyof typeof CASES]?: HostProps } =
  {
    image: IMAGE_SOURCE,
  };

/** Every (kind, key) pair a create may declare, read from the wire schema. */
export function schemaPairs(): { tag: string; keys: string[] }[] {
  return kindSchema.options.flatMap((option) =>
    Object.entries(option.shape).flatMap(([tag, schema]) =>
      "shape" in schema ? [{ tag, keys: Object.keys(schema.shape) }] : [],
    ),
  );
}

/** Every pair with a case: those of the schema without the `UNSENT` ones. */
export const PAIRS = schemaPairs().flatMap(({ tag, keys }) => {
  const unsent = new Set(lookup<readonly string[]>(UNSENT, tag));
  return keys
    .filter((key) => !unsent.has(key))
    .map((key) => ({ tag, key, name: `${tag}.${key}` }));
});

/** `table[key]`, for a key read from the schema rather than known to tsc. */
export function lookup<Value>(
  table: Readonly<Record<string, Value>>,
  key: string,
): Value | undefined {
  return table[key];
}

/** A deep copy that keeps functions, so every render declares new objects. */
export function fresh(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(fresh);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, entry]) => [key, fresh(entry)]),
  );
}
