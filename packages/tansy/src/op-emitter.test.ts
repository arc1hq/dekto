import { describe, expect, test } from "vitest";
import type {
  Accessibility,
  AccessibilityState,
  AccessibilityValue,
  Batch,
  Chevron,
  Color,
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
  PropsPatch,
  SelectionConfig,
  Split,
  SplitPane,
  Table,
  TableCell,
} from "./protocol.js";
import { kind as kindSchema, propsPatch } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";

/*
 * The emitter maps every wire prop by hand in up to four places: the create
 * declaration, the change test, the "anything changed" condition and the patch
 * write. A prop missing from one of them is silent: nothing throws, native just keeps
 * a stale value. This file drives every (kind, key) pair the create schemas declare
 * through the real reconciler and emitter, one prop at a time, so such a gap fails
 * here with the kind and key in the test name. A compound prop also changes each of
 * its fields alone, so a comparison that drops one field's term fails too.
 */

const ENTRY = `import React from 'react';
import {createRoot} from './src/index.ts';
const root = createRoot(0);
globalThis.api = {render(type, props) { root.render(React.createElement(type, props)); }};`;

/** The development bundle tests use, and the minified production one apps ship. */
const BUNDLES = [
  { mode: "development", script: await compile(ENTRY) },
  {
    mode: "production",
    script: await compile(ENTRY, { production: true, minify: true }),
  },
];

type HostProps = Readonly<Record<string, unknown>>;

/** A change of one wire prop from `from` to `to`, run in a realm of its own. */
interface Variant {
  readonly from: HostProps;
  readonly to: HostProps;
}

/** What removing a patched prop sends. */
type Removal =
  /** One patch of the key alone: `removed`, or `"reset"` when omitted. */
  | { readonly removed?: unknown }
  /** The prop cannot be removed, for the reason given. */
  | { readonly unremovable: string }
  /** Removal sends nothing, for the reason given. */
  | { readonly removalSendsNothing: string };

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
  /** A change sends nothing, for the reason given. */
  | {
      readonly sends: "nothing";
      readonly changed: HostProps;
      readonly why: string;
    };

type WireCase = {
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

const press = () => {};
const translucent = { opacity: 0.5 };
const fainter = { opacity: 0.25 };

/** A style overlay: declared, changed and reset like any other style. */
const overlay = (prop: string): WireCase => ({
  declared: { [prop]: translucent },
  sends: "patch",
  changed: { [prop]: fainter },
});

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
  focusable: flag("focusable", true),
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
 * TextInput, Slider and Stepper create focusable when `focusable` is absent, so
 * these kinds declare false to show the create sends the declared value. Update
 * compares `Boolean(focusable)`, so false then absent sends nothing.
 */
const DEFAULT_FOCUSABLE: WireCase = {
  declared: { focusable: false },
  sends: "patch",
  changed: { focusable: true },
  removalSendsNothing:
    "kept as found and reported, not fixed here: native stays unfocusable, though a new mount of the same props is focusable",
};

const black: Color = [0, 0, 0, 255];
const white: Color = [255, 255, 255, 255];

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
// One channel off the default divider colour, so only the colour term sees it.
const DIVIDER: Color = [0, 0, 0, 39];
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
type KindProps<Tag extends keyof Kind> = NonNullable<Kind[Tag]>;

/**
 * One case per key of every kind's create declaration. tsc rejects this table when
 * `Kind` gains a kind or a kind's props gain a key without a case here.
 */
const CASES: {
  readonly [Tag in Exclude<keyof Kind, "raw">]: {
    readonly [Key in keyof KindProps<Tag>]-?: WireCase;
  };
} = {
  view: {
    ...LEAF,
    inactive_style: overlay("inactiveStyle"),
    selected_style: overlay("selectedStyle"),
    context_menu: { declared: { onContextMenu: press }, sends: "patch" },
    window_drag: { declared: { windowDrag: true }, sends: "patch" },
    drop: { declared: { onFileDrop: press }, sends: "patch" },
    drop_style: overlay("dropStyle"),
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
        divider_color: { divider_color: DIVIDER },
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
        color: { color: white },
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
    inactive_style: overlay("inactiveStyle"),
    selected_style: overlay("selectedStyle"),
    context_menu: { declared: { onContextMenu: press }, sends: "patch" },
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
    focusable: DEFAULT_FOCUSABLE,
    inactive_style: overlay("inactiveStyle"),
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
    inactive_style: overlay("inactiveStyle"),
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
    track_color: slider("track_color", black, white),
    fill_color: slider("fill_color", black, white),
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
      why: "kept as found and reported, not fixed here: the emitter never patches date, though protocol.md and core accept a set on a date Stepper; DatePicker remounts instead",
    },
    wraps: stepper("wraps", true, false),
    autorepeat: stepper("autorepeat", true, false),
    disabled: stepper("disabled", true, false),
    value_change: stepper("value_change", true, false),
  },
};

/** The host type that renders each wire kind. */
const HOST_TYPES: { readonly [Tag in keyof typeof CASES]: string } = {
  view: "View",
  text: "Text",
  text_input: "TextInput",
  image: "Image",
  activity_indicator: "ActivityIndicator",
  slider: "Slider",
  stepper: "Stepper",
};

/** Props every case of a kind carries, unless the case declares them itself. */
const KIND_ALWAYS: { readonly [Tag in keyof typeof CASES]?: HostProps } = {
  image: IMAGE_SOURCE,
};

/** Every (kind, key) pair a create may declare, read from the wire schema. */
function schemaPairs(): { tag: string; keys: string[] }[] {
  return kindSchema.options.flatMap((option) =>
    Object.entries(option.shape).flatMap(([tag, schema]) =>
      "shape" in schema ? [{ tag, keys: Object.keys(schema.shape) }] : [],
    ),
  );
}

/** Every key some kind creates, by the protocol types. */
type CreatedKey = {
  [Tag in Exclude<keyof Kind, "raw">]: keyof KindProps<Tag>;
}[Exclude<keyof Kind, "raw">];

/**
 * Keys in `PropsPatch` but in no create declaration, and the reverse. The check is
 * tsc's: it names any key either set gains as missing from `{}`. The test below
 * only references these, so they stay in use.
 */
const PATCHED_NEVER_CREATED: Record<
  Exclude<keyof PropsPatch, CreatedKey>,
  never
> = {};
const CREATED_NEVER_PATCHED: Record<
  Exclude<CreatedKey, keyof PropsPatch>,
  never
> = {};

const PAIRS = schemaPairs().flatMap(({ tag, keys }) =>
  keys.map((key) => ({ tag, key, name: `${tag}.${key}` })),
);

/** `table[key]`, for a key read from the schema rather than known to tsc. */
function lookup<Value>(
  table: Readonly<Record<string, Value>>,
  key: string,
): Value | undefined {
  return table[key];
}

/** A deep copy that keeps functions, so every render declares new objects. */
function fresh(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(fresh);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, entry]) => [key, fresh(entry)]),
  );
}

/** One op per entry: its name, and a patch's keys. */
function summary(batch: Batch | undefined): string[] {
  return (batch?.ops ?? []).map((op) =>
    op.op === "patch" ? `patch ${Object.keys(op.props).join(",")}` : op.op,
  );
}

function host(script: string, type: string, always: HostProps) {
  const realm = createRealm(script);
  const api = realm.globals.api as {
    render(type: string, props: unknown): void;
  };
  return {
    realm,
    /** Renders `always` with `props` and returns the batch it committed, if any. */
    render(props: HostProps): Batch | undefined {
      const before = realm.batches.length;
      api.render(type, fresh({ ...always, ...props }));
      realm.drain();
      return realm.batches.length > before ? realm.batches.at(-1) : undefined;
    },
  };
}

/** `key` of the create declaration in `batch`, or undefined without a create. */
function createdValue(batch: Batch | undefined, key: string): unknown {
  const created = batch?.ops.find((op) => op.op === "create");
  if (created?.op !== "create") return undefined;
  const declaration = Object.values(created.kind)[0];
  return typeof declaration === "object" && declaration !== null
    ? Object.getOwnPropertyDescriptor(declaration, key)?.value
    : undefined;
}

/** `key` of the first op of `batch`, when it is a patch. */
function patchValue(batch: Batch | undefined, key: string): unknown {
  const op = batch?.ops[0];
  return op?.op === "patch"
    ? Object.getOwnPropertyDescriptor(op.props, key)?.value
    : undefined;
}

/** The value a `{set}` patch sets. */
function setOf(patched: unknown): unknown {
  return typeof patched === "object" && patched !== null
    ? Object.getOwnPropertyDescriptor(patched, "set")?.value
    : undefined;
}

/**
 * A wire value as two declarations of the same props compare. An image source
 * carries a request counter that each realm and each change advance, so only its
 * value counts.
 */
function comparable(key: string, value: unknown): unknown {
  if (key !== "source" || typeof value !== "object" || value === null)
    return value;
  return Object.getOwnPropertyDescriptor(value, "value")?.value;
}

describe("the wire prop cases", () => {
  test("the schema's kinds are the kinds cases cover", () => {
    expect(Object.keys(CASES).sort()).toEqual(
      schemaPairs()
        .map(({ tag }) => tag)
        .sort(),
    );
  });

  test("every patchable key is a key some kind creates", () => {
    expect({ ...PATCHED_NEVER_CREATED, ...CREATED_NEVER_PATCHED }).toEqual({});
    const created = new Set(PAIRS.map(({ key }) => key));
    expect(
      Object.keys(propsPatch.shape).filter((key) => !created.has(key)),
    ).toEqual([]);
    expect([...created].filter((key) => !(key in propsPatch.shape))).toEqual(
      [],
    );
  });

  test("no case names a key its kind's schema lacks", () => {
    const declared = new Set(PAIRS.map(({ name }) => name));
    const stale = Object.entries(CASES).flatMap(([tag, cases]) =>
      Object.keys(cases)
        .map((key) => `${tag}.${key}`)
        .filter((name) => !declared.has(name)),
    );
    expect(stale).toEqual([]);
  });

  // A patch case checks its values only on a patch that re-declares a value.
  test("every patch case changes, varies or removes its prop", () => {
    const unchecked = Object.entries(CASES).flatMap(([tag, cases]) =>
      Object.entries<WireCase>(cases)
        .filter(
          ([, wire]) =>
            wire.sends === "patch" &&
            wire.changed === undefined &&
            (wire.variants ?? []).length === 0 &&
            ("unremovable" in wire || "removalSendsNothing" in wire),
        )
        .map(([key]) => `${tag}.${key}`),
    );
    expect(unchecked).toEqual([]);
  });
});

describe.for(BUNDLES)("every wire prop of every kind, $mode", ({ script }) => {
  test.for(PAIRS)(
    "$name reaches the create and changes alone",
    ({ tag, key, name }) => {
      const wire = lookup<Readonly<Record<string, WireCase>>>(CASES, tag)?.[
        key
      ];
      const kindType = lookup(HOST_TYPES, tag);
      if (wire === undefined || kindType === undefined)
        throw new Error(`${name} has no case in op-emitter.test.ts`);
      const hostType = wire.type ?? kindType;
      const always = { ...lookup(KIND_ALWAYS, tag), ...wire.always };
      const only = [`patch ${key}`];
      const realms: ReturnType<typeof host>["realm"][] = [];
      const open = () => {
        const opened = host(script, hostType, always);
        realms.push(opened.realm);
        return opened.render;
      };
      /** What a create of `props` declares for `key`, in a realm of its own. */
      const createdBy = (props: HostProps) =>
        comparable(key, createdValue(open()(props), key));
      /** Renders `props` and expects one patch of `key` that sets what a create does. */
      const expectLonePatch = (
        render: (props: HostProps) => Batch | undefined,
        props: HostProps,
        step: string,
      ) => {
        const batch = render(props);
        expect(summary(batch), `${name} ${step}`).toEqual(only);
        const patched = patchValue(batch, key);
        expect(patched, `${name} ${step}`).toHaveProperty("set");
        expect(comparable(key, setOf(patched)), `${name} ${step}`).toEqual(
          createdBy(props),
        );
      };

      const render = open();
      const created = render(wire.declared);
      expect(
        created?.ops.find((op) => op.op === "create"),
        `${name} create`,
      ).toBeDefined();
      const declaredValue = comparable(key, createdValue(created, key));
      expect(declaredValue, `${name} create`).not.toBeUndefined();
      expect(summary(render(wire.declared)), `${name} equal render`).toEqual(
        [],
      );

      if (wire.sends === "nothing") {
        expect(summary(render(wire.changed)), `${name} change`).toEqual([]);
      } else if (wire.sends !== "patch") {
        expect(summary(render(wire.changed)), `${name} change`).toEqual([
          wire.sends,
        ]);
      } else {
        if (wire.changed) {
          expectLonePatch(render, wire.changed, "change");
          expectLonePatch(render, wire.declared, "change back");
        }
        for (const [index, { from, to }] of (wire.variants ?? []).entries()) {
          const step = `variant ${index}`;
          const variant = open();
          expect(
            createdValue(variant(from), key),
            `${name} ${step} create`,
          ).not.toBeUndefined();
          expect(summary(variant(from)), `${name} ${step} equal`).toEqual([]);
          expectLonePatch(variant, to, `${step} change`);
          expectLonePatch(variant, from, `${step} change back`);
        }
        if ("removalSendsNothing" in wire) {
          expect(summary(render({})), `${name} removal`).toEqual([]);
        } else if (!("unremovable" in wire)) {
          const removed = render({});
          expect(summary(removed), `${name} removal`).toEqual(only);
          expect(patchValue(removed, key), `${name} removal`).toEqual(
            wire.removed ?? "reset",
          );
          expectLonePatch(render, wire.declared, "declared again");
        }
      }
      for (const realm of realms) {
        expect(realm.caught, name).toEqual([]);
        expect(realm.errors, name).toEqual([]);
      }
    },
  );
});
