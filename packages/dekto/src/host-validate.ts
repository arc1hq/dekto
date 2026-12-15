import { isRole, unknownValue } from "./accessibility.js";
import type {
  Chevron,
  FocusGroup,
  Multiline,
  OutlineRow,
  Split,
  SplitPane,
  Table,
  TableCell,
  Toolbar,
} from "./protocol.js";
import type { HostLayer, HostProps } from "./shadow-tree.js";

// Render-time checks of host props, which throw before anything commits, and the value
// comparisons the emitter's update uses to decide whether a declaration changed. Nothing
// here emits an op.

export function multilineEqual(left: Multiline, right: Multiline): boolean {
  return (
    left.enter === right.enter &&
    left.min_lines === right.min_lines &&
    left.max_lines === right.max_lines
  );
}

/** Every field but `columns` filled; `columns` stays absent unless declared. */
export type CanonicalFocusGroup =
  | {
      orientation: "horizontal" | "vertical";
      wrap: boolean;
      activation: "manual" | "automatic";
    }
  | {
      orientation: "both";
      wrap: boolean;
      activation: "manual" | "automatic";
      columns?: number;
    };

/** A declared `focusEntry`, which must be on a View and a u32 as native decodes it (v52); throws otherwise. */
export function focusEntryOf(type: string, entry: number | undefined) {
  if (
    entry !== undefined &&
    (type !== "View" ||
      !Number.isInteger(entry) ||
      entry < 0 ||
      entry >= 2 ** 32)
  )
    throw new TypeError(`Invalid focusEntry on ${type}`);
  return entry;
}

/** Canonical declaration used for equality and wire emission. */
export function normalizeFocusGroup(
  type: string,
  group: FocusGroup | undefined,
): CanonicalFocusGroup | undefined {
  if (group === undefined) return undefined;
  if (type !== "View")
    throw new TypeError(`${type} does not support focusGroup`);
  if (
    group === null ||
    typeof group !== "object" ||
    Array.isArray(group) ||
    Object.keys(group).some(
      (key) => !["orientation", "wrap", "activation", "columns"].includes(key),
    ) ||
    (group.orientation !== undefined &&
      !["horizontal", "vertical", "both"].includes(group.orientation)) ||
    (group.wrap !== undefined && typeof group.wrap !== "boolean") ||
    (group.activation !== undefined &&
      !["manual", "automatic"].includes(group.activation)) ||
    (group.columns !== undefined &&
      (!Number.isInteger(group.columns) ||
        group.columns < 1 ||
        group.columns > 1024 ||
        (group.orientation ?? "both") !== "both"))
  )
    throw new TypeError("Invalid focusGroup declaration");
  const wrap = group.wrap ?? true;
  const activation = group.activation ?? "manual";
  if (group.orientation === "horizontal" || group.orientation === "vertical")
    return { orientation: group.orientation, wrap, activation };
  return group.columns === undefined
    ? { orientation: "both", wrap, activation }
    : { orientation: "both", wrap, activation, columns: group.columns };
}

/** Props only some host kinds may carry, and the error every other kind gets. */
interface KindRule {
  readonly props: readonly (keyof HostProps)[];
  readonly kinds: readonly string[];
  /** A falsy value counts as absent; set for the two props that always tested truthiness. */
  readonly falsyIsAbsent?: true;
  readonly message: (type: string) => string;
}

const WINDOW_DRAG_ERROR = "windowDrag requires true on View";

const VIEW: readonly string[] = ["View"];

const TEXT: readonly string[] = ["Text"];

/**
 * Every prop only some host kinds may carry, grouped by where it is checked. Each
 * path checks its groups at the point it always has, and each group in its order,
 * so the error that wins does not change; protocol.test.ts pins those orders. Core
 * checks the shapes these declare (an outline row's list parent, a table's cells) at
 * batch end; this only rejects the wrong kind. Value checks stay with each prop's
 * other validation.
 */
const KIND_ONLY = {
  /** Checked when React creates an instance, before anything commits, and on update. */
  dragDropAndContextMenu: [
    {
      props: ["windowDrag"],
      kinds: VIEW,
      message: () => WINDOW_DRAG_ERROR,
    },
    {
      props: ["onFileDrop", "dropStyle"],
      kinds: VIEW,
      message: (type) => `${type} does not support file drops`,
    },
    {
      props: ["onContextMenu"],
      kinds: ["View", "Text"],
      falsyIsAbsent: true,
      message: (type) => `${type} does not support onContextMenu`,
    },
    {
      props: ["onLayout"],
      kinds: ["View", "Text", "TextInput", "Image"],
      falsyIsAbsent: true,
      message: (type) => `${type} does not support onLayout`,
    },
    {
      props: ["stickToEnd", "onAtEndChange"],
      kinds: VIEW,
      falsyIsAbsent: true,
      message: (type) => `${type} does not support stickToEnd`,
    },
  ],
  /** Checked when React creates an instance, after its styles, and on update. */
  structure: [
    {
      props: ["split", "splitPane", "splitPaneHandle"],
      kinds: VIEW,
      message: (type) => `${type} cannot be a split view or pane`,
    },
    {
      props: ["outlineRow"],
      kinds: VIEW,
      message: (type) => `${type} cannot be an outline row`,
    },
    {
      props: ["table", "tableCell"],
      kinds: VIEW,
      message: (type) => `${type} cannot be a table or a table cell`,
    },
    {
      props: ["chevron"],
      kinds: VIEW,
      falsyIsAbsent: true,
      message: (type) => `${type} cannot draw a chevron`,
    },
    {
      props: ["toolbar", "toolbarItemHandle", "onToolbarOverflow"],
      kinds: VIEW,
      falsyIsAbsent: true,
      message: (type) => `${type} cannot take part in a toolbar`,
    },
  ],
  /** Checked with the line-limit values, at render and on update. */
  textLines: [
    {
      props: ["numberOfLines", "ellipsizeMode"],
      kinds: TEXT,
      message: (type) => `${type} does not support Text line limits`,
    },
  ],
} satisfies Record<string, readonly KindRule[]>;

/** Throws the error of the first rule in `rules` that `type` breaks. */
function validateKindProps(
  type: string,
  props: HostProps,
  rules: readonly KindRule[],
): void {
  for (const rule of rules) {
    if (rule.kinds.includes(type)) continue;
    for (const prop of rule.props) {
      const value = props[prop];
      if (rule.falsyIsAbsent ? value : value !== undefined)
        throw new TypeError(rule.message(type));
    }
  }
}

/** Rejects split, outline, table, chevron and toolbar declarations on kinds that cannot carry them. */
export function validateStructure(type: string, props: HostProps): void {
  validateKindProps(type, props, KIND_ONLY.structure);
}

// Create sends none of the declarations below for a falsy value, so these compare every
// falsy value as absence.
export function sameOutlineRow(
  left: OutlineRow | undefined,
  right: OutlineRow | undefined,
): boolean {
  if (!left || !right) return !left === !right;
  return (
    left.level === right.level &&
    left.expandable === right.expandable &&
    left.expanded === right.expanded
  );
}

/**
 * Components rebuild the declaration each render, so it compares by value: the
 * direction (omitted is `down`), the channels and the inactive channels, as one string.
 */
export function chevronKey(chevron: Chevron | undefined): string | undefined {
  return (
    chevron &&
    `${chevron.direction ?? "down"}${chevron.color}/${chevron.inactive_color ?? ""}`
  );
}

/** Compares by value: the role and, for an item, its priority (omitted is standard). */
export function toolbarKey(toolbar: Toolbar | undefined): string | undefined {
  return (
    toolbar && Object.keys(toolbar) + (toolbar.item?.priority ?? "standard")
  );
}

/** `{}` and `{alternating: false}` are the same declaration. */
export function sameTable(
  left: Table | undefined,
  right: Table | undefined,
): boolean {
  if (!left || !right) return !left === !right;
  return (left.alternating ?? false) === (right.alternating ?? false);
}

export function sameTableCell(
  left: TableCell | undefined,
  right: TableCell | undefined,
): boolean {
  if (!left || !right) return !left === !right;
  return left.column === right.column;
}

/** Absent fields mean their native defaults, so canonical and full forms compare equal. */
export function sameSplit(
  left: Split | undefined,
  right: Split | undefined,
): boolean {
  if (!left || !right) return !left === !right;
  const leftColor = left.divider_color ?? DEFAULT_DIVIDER_COLOR;
  const rightColor = right.divider_color ?? DEFAULT_DIVIDER_COLOR;
  return (
    (left.direction ?? "row") === (right.direction ?? "row") &&
    (left.thickness ?? 1) === (right.thickness ?? 1) &&
    leftColor.every((channel, index) => channel === rightColor[index]) &&
    (left.split_change ?? false) === (right.split_change ?? false) &&
    (left.drag ?? "adjacent") === (right.drag ?? "adjacent") &&
    (left.divider_inset ?? 0) === (right.divider_inset ?? 0)
  );
}

/** As `sameSplit`; the initial-state fields count, so a host View that changes them patches. */
export function sameSplitPane(
  left: SplitPane | undefined,
  right: SplitPane | undefined,
): boolean {
  if (!left || !right) return !left === !right;
  return (
    (left.min ?? 0) === (right.min ?? 0) &&
    left.max === right.max &&
    (left.priority ?? 250) === (right.priority ?? 250) &&
    (left.collapsible ?? false) === (right.collapsible ?? false) &&
    left.default_size === right.default_size &&
    (left.default_collapsed ?? false) === (right.default_collapsed ?? false)
  );
}

/** The wire default of `split.divider_color`. */
const DEFAULT_DIVIDER_COLOR: readonly number[] = [0, 0, 0, 38];

/**
 * Rejects window drag, file drops, context menus, layout events and staying at the end on
 * host kinds that cannot carry them, then invalid window drag and file drop values, which
 * only a View reaches.
 */
export function validateDragDropAndContextMenu(
  type: string,
  props: HostProps,
): void {
  validateKindProps(type, props, KIND_ONLY.dragDropAndContextMenu);
  if (props.windowDrag !== undefined && props.windowDrag !== true)
    throw new TypeError(WINDOW_DRAG_ERROR);
  if (props.onFileDrop !== undefined && typeof props.onFileDrop !== "function")
    throw new TypeError("onFileDrop must be a function");
}

export const isObject = (value: unknown): value is object =>
  typeof value === "object" && value !== null;

/**
 * Rejects a `layer` that `anchorToken` and `wireLayer` cannot read: not an object, a
 * popover whose anchor is not an object, or no popover on a host type that needs one.
 * Native checks the rest of the declaration.
 */
export function validateLayer(
  type: string,
  layer: HostLayer | undefined,
): void {
  const popover = type === "Popover" || type === "PopoverLayer";
  if (
    !isObject(layer) ||
    ("popover" in layer ? !isObject(layer.popover?.anchor) : popover)
  )
    throw new TypeError(
      `${type} needs a ${popover ? "popover" : "layer"} declaration`,
    );
}

export function validateIndicator(props: HostProps): void {
  if (props.children !== undefined && props.children !== null)
    throw new TypeError("ActivityIndicator cannot contain children");
  if (props.scroll !== undefined || props.list !== undefined)
    throw new TypeError(
      "ActivityIndicator cannot scroll or virtualize children",
    );
  if (props.animating !== undefined && typeof props.animating !== "boolean")
    throw new TypeError("ActivityIndicator animating must be boolean");
}

/** Native rejects press on the arrows-only leaf; report it before emission. */
export function validateStepper(props: HostProps): void {
  if (props.onPress) throw new TypeError("Stepper does not support onPress");
}

/** Absent policy fields mean their native defaults. */
export function sameSelectionConfig(
  left: import("./protocol.js").SelectionConfig | undefined,
  right: import("./protocol.js").SelectionConfig | undefined,
): boolean {
  if (left === undefined || right === undefined) return left === right;
  return (
    left.mode === right.mode &&
    (left.allow_empty ?? true) === (right.allow_empty ?? true) &&
    (left.highlight ?? "native") === (right.highlight ?? "native")
  );
}

/** Empty metadata and absence have the same native meaning. */
export function sameRowMetadata(
  left: import("./protocol.js").ListConfig["row_metadata"],
  right: import("./protocol.js").ListConfig["row_metadata"],
): boolean {
  if (left === right) return true;
  if ((left?.length ?? 0) !== (right?.length ?? 0)) return false;
  return (left ?? []).every((entry, index) => {
    const previous = right?.[index];
    return (
      entry.index === previous?.index &&
      entry.kind === previous.kind &&
      entry.sticky === previous.sticky
    );
  });
}

/** Compare wire declarations without making object identity a native mutation. */
export function equalLayer(
  left: HostLayer | undefined,
  right: HostLayer | undefined,
): boolean {
  if (left === right) return true;
  if (left === undefined || right === undefined) return false;
  if ("modal" in left)
    return (
      "modal" in right &&
      left.modal.animation === right.modal.animation &&
      left.modal.open === right.modal.open
    );
  if ("sheet" in left)
    return (
      "sheet" in right &&
      (left.sheet.open ?? true) === (right.sheet.open ?? true)
    );
  if (!("popover" in right)) return false;
  const previous = left.popover;
  const next = right.popover;
  // Tokens compare by identity; the flush resolves a token's anchor ID separately.
  const before = previous.anchor;
  const after = next.anchor;
  const anchorEqual =
    before === after ||
    ("node" in before
      ? "node" in after && before.node === after.node
      : "point" in before &&
        "point" in after &&
        before.point[0] === after.point[0] &&
        before.point[1] === after.point[1]);
  return (
    anchorEqual &&
    previous.side === next.side &&
    previous.align === next.align &&
    previous.offset === next.offset &&
    previous.match_width === next.match_width &&
    previous.navigation === next.navigation &&
    (previous.initial_focus ?? "first") === (next.initial_focus ?? "first")
  );
}

/**
 * Refuses an `accessibilityRole` outside native's catalogue, which only untyped code
 * can pass, and `"searchbox"` on any host but a TextInput, which native rejects; the
 * types allow it on TextInput alone. An absent role costs one read.
 */
export function validateRole(type: string, props: HostProps): void {
  const role = props.accessibilityRole;
  if (role === undefined) return;
  if (!isRole(role)) throw unknownValue("accessibilityRole", role);
  if (role === "searchbox" && type !== "TextInput")
    throw new TypeError(`${type} cannot be a searchbox; render a SearchField`);
}

/**
 * A TextInput's props with a null `value` (JSON's "no text") as the empty text: the
 * input is controlled and shows it, as one mounted with null always was.
 */
export function inputProps(props: HostProps): HostProps {
  return props.value === null ? { ...props, value: "" } : props;
}

/** The text props a TextInput declares; each is a string when present. */
const INPUT_TEXTS = ["value", "defaultValue", "placeholder"] as const;

/**
 * Rejects a TextInput text that is not a string, and an `editable` that is not a
 * boolean: native decodes both strictly, and only untyped code can pass either.
 */
export function validateInputText(props: HostProps): void {
  for (const name of INPUT_TEXTS) {
    const text = props[name];
    if (text !== undefined && typeof text !== "string")
      throw new TypeError(`TextInput ${name} must be a string`);
  }
  if (props.editable !== undefined && typeof props.editable !== "boolean")
    throw new TypeError("editable must be a boolean");
}

export function validateTextLines(type: string, props: HostProps): void {
  validateKindProps(type, props, KIND_ONLY.textLines);
  if (
    props.numberOfLines !== undefined &&
    (!Number.isInteger(props.numberOfLines) ||
      props.numberOfLines < 1 ||
      props.numberOfLines > 65535)
  )
    throw new TypeError(
      "Text numberOfLines must be an integer from 1 through 65535",
    );
  if (
    props.ellipsizeMode !== undefined &&
    !["tail", "middle", "head", "clip"].includes(props.ellipsizeMode)
  )
    throw new TypeError(
      "Text ellipsizeMode must be tail, middle, head or clip",
    );
}
