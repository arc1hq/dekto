import {
  accessibilityDeclaration,
  accessibilityEqual,
  isRole,
  unknownValue,
} from "./accessibility.js";
import type { Host } from "./host.js";
import {
  type Chevron,
  type Combobox,
  type FocusGroup,
  type Kind,
  type Layer,
  type Multiline,
  type Op,
  type OutlineRow,
  PROTOCOL_VERSION,
  type Props,
  type PropsPatch,
  type SetInputStateOp,
  type Split,
  type SplitPane,
  type Table,
  type TableCell,
  type TextInputNodeProps,
  type TextNodeProps,
  type TextSelection,
  type Toolbar,
} from "./protocol.js";
import type {
  AnchorToken,
  HostCombobox,
  HostLayer,
  HostProps,
  ListRows,
  ListScrollRequest,
  ListSelectionRequest,
  SplitPaneCommand,
} from "./shadow-tree.js";
import {
  type ChildNode,
  clampStepper,
  declaredHidden,
  type ElementNode,
  inactiveOverlay,
  initialNative,
  link,
  nativeId,
  type ParentNode,
  type RawNode,
  type SliderNode,
  type StepperNode,
  selectedOverlay,
  snapSlider,
  type TextInputNode,
  unlink,
  validateImageProps,
} from "./shadow-tree.js";
import { normalizeOverlay, normalizeStyle } from "./style.js";
import { stylesEqual } from "./style-equality.js";
import { boundedText, fieldText } from "./wire-text.js";

/** The most operations native decodes in one batch; mirrors dekto-core's `MAX_OPS`. */
const MAX_OPS = 100_000;

/**
 * An input's text as native stores it (`fieldText`): lone surrogates become U+FFFD,
 * and each line break one LF in a multiline input and one space in a single-line one.
 */
function inputText(instance: TextInputNode, text: string): string {
  return fieldText(text, instance.props.multiline !== undefined);
}

/**
 * The controlled text native must hold, normalized as `inputText` once per distinct
 * string: an app keeping `\r\n`, or half an emoji, in its state then compares equal
 * to native's text instead of requesting it again after every ack, so a controlled
 * echo settles.
 */
function inputValue(instance: TextInputNode): string | undefined {
  const value = instance.props.value;
  if (value === undefined) return value;
  const memo = instance.normalizedValue;
  if (memo !== null && memo.raw === value) return memo.text;
  const text = inputText(instance, value);
  // Reused, so typing allocates no memo per keystroke.
  if (memo === null) instance.normalizedValue = { raw: value, text };
  else {
    memo.raw = value;
    memo.text = text;
  }
  return text;
}

function multilineEqual(left: Multiline, right: Multiline): boolean {
  return (
    left.enter === right.enter &&
    left.min_lines === right.min_lines &&
    left.max_lines === right.max_lines
  );
}

/**
 * Whether a controlled input, slider or stepper differs from the latest native
 * snapshot and has not requested that revision. Text composition defers
 * reconciliation; numeric comparisons use native snapping or clamping so
 * rounded and clamped echoes send nothing.
 */
export function owesInputRequest(
  instance: TextInputNode | SliderNode | StepperNode,
): boolean {
  if (instance.type === "Stepper") {
    const value = instance.props.stepper?.value;
    return (
      instance.controlled &&
      value !== undefined &&
      clampStepper(instance.props.stepper ?? {}, value) !==
        instance.native.value &&
      instance.requested !== instance.native.revision
    );
  }
  if (instance.type === "Slider") {
    const value = instance.props.slider?.value;
    return (
      instance.controlled &&
      value !== undefined &&
      snapSlider(instance.props.slider ?? {}, value) !==
        instance.native.value &&
      instance.requested !== instance.native.revision
    );
  }
  const value = inputValue(instance);
  const selection = instance.props.inputSelection;
  return (
    instance.controlled &&
    value !== undefined &&
    (value !== instance.native.text ||
      (selection !== undefined &&
        (selection.anchor !== instance.native.selection.anchor ||
          selection.head !== instance.native.selection.head))) &&
    !instance.native.composing &&
    instance.requested !== instance.native.revision
  );
}
const isHighSurrogate = (unit: number) => unit >= 0xd800 && unit <= 0xdbff;
const isLowSurrogate = (unit: number) => unit >= 0xdc00 && unit <= 0xdfff;
/** Moves an endpoint back if mapping would split a surrogate pair. */
function fixSurrogateBoundary(offset: number, text: string): number {
  return offset > 0 &&
    isHighSurrogate(text.charCodeAt(offset - 1)) &&
    isLowSurrogate(text.charCodeAt(offset))
    ? offset - 1
    : offset;
}
/**
 * Maps both endpoints through the changed middle, preserving unchanged prefix
 * offsets and suffix distances from the end without reversing the selection.
 */
function mapSelection(
  selection: TextSelection,
  native: string,
  text: string,
): TextSelection {
  const sharedLength = Math.min(native.length, text.length);
  let prefixLength = 0;
  while (
    prefixLength < sharedLength &&
    native.charCodeAt(prefixLength) === text.charCodeAt(prefixLength)
  )
    prefixLength++;
  let suffixLength = 0;
  while (
    suffixLength < sharedLength - prefixLength &&
    native.charCodeAt(native.length - suffixLength - 1) ===
      text.charCodeAt(text.length - suffixLength - 1)
  )
    suffixLength++;

  const nativeMiddleEnd = native.length - suffixLength;
  const textMiddleEnd = text.length - suffixLength;
  function mapOffset(offset: number): number {
    // Prefer the suffix at an empty middle so a rejected deletion restores the
    // caret after the deleted text. An empty prefix has no endpoint to preserve.
    const mapped =
      offset >= nativeMiddleEnd
        ? text.length - (native.length - offset)
        : prefixLength > 0 && offset <= prefixLength
          ? offset
          : textMiddleEnd;
    return fixSurrogateBoundary(mapped, text);
  }
  return {
    anchor: mapOffset(selection.anchor),
    head: mapOffset(selection.head),
  };
}
/** The request an input owes, against the observed revision, never a predicted one. */
function inputRequest(instance: TextInputNode): SetInputStateOp | undefined {
  const value = inputValue(instance);
  if (
    instance.id === null ||
    value === undefined ||
    !owesInputRequest(instance)
  )
    return undefined;
  instance.requested = instance.native.revision;
  return {
    op: "set_input_state",
    id: nativeId(instance),
    expected_revision: instance.native.revision,
    text: value,
    selection:
      instance.props.inputSelection ??
      mapSelection(instance.native.selection, instance.native.text, value),
  };
}
/** A numeric control's declaration in `props`, by host type. */
function numericDeclaration(
  type: "Slider" | "Stepper",
  props: HostProps,
): { value?: number; default_value?: number } | undefined {
  return type === "Slider" ? props.slider : props.stepper;
}

/** Requests use observed revisions and share the input commit mechanism. */
function numericRequest(
  instance: SliderNode | StepperNode,
): Extract<Op, { op: "set_slider_value" | "set_stepper_value" }> | undefined {
  const value = numericDeclaration(instance.type, instance.props)?.value;
  if (
    instance.id === null ||
    value === undefined ||
    !owesInputRequest(instance)
  )
    return undefined;
  instance.requested = instance.native.revision;
  return {
    op: instance.type === "Slider" ? "set_slider_value" : "set_stepper_value",
    id: nativeId(instance),
    expected_revision: instance.native.revision,
    value,
  };
}

/**
 * The component a development warning names: a date-mode Stepper is a DatePicker.
 * Called only from development branches, so production bundles drop it.
 */
function warningName(type: "Slider" | "Stepper", props: HostProps): string {
  return type === "Stepper" && props.stepper?.date !== undefined
    ? "DatePicker"
    : type;
}

/** Warn once without ever emitting a mounted value patch. */
function warnNumeric(
  instance: SliderNode | StepperNode,
  props: HostProps,
): void {
  if (process.env.NODE_ENV === "production") return;
  const declaration = numericDeclaration(instance.type, props);
  if (
    !instance.modeWarned &&
    (declaration?.value !== undefined) !== instance.controlled
  ) {
    instance.modeWarned = true;
    console.warn(
      `${warningName(instance.type, props)}: switching between value and defaultValue needs a remount (change its key)`,
    );
  }
  if (
    !instance.conflictWarned &&
    declaration?.value !== undefined &&
    declaration.default_value !== undefined
  ) {
    instance.conflictWarned = true;
    console.warn(
      `${warningName(instance.type, props)}: defaultValue is ignored when value is set`,
    );
  }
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

function columnsOf(group: CanonicalFocusGroup | undefined): number | undefined {
  return group?.orientation === "both" ? group.columns : undefined;
}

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

/** The `focusable` native holds for `props`; null is absence, which each kind defaults. */
function focusableOf(type: ElementNode["type"], props: HostProps): boolean {
  return Boolean(
    props.focusable ??
      (type === "TextInput" || type === "Slider" || type === "Stepper"),
  );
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
function sameOutlineRow(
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
function chevronKey(chevron: Chevron | undefined): string | undefined {
  return (
    chevron &&
    `${chevron.direction ?? "down"}${chevron.color}/${chevron.inactive_color ?? ""}`
  );
}

/** Native press interest: `onPress`, or a toolbar's » activation (`toolbar_overflow`). */
function pressable(props: HostProps): boolean {
  return Boolean(props.onPress || props.onToolbarOverflow);
}

/** Compares by value: the role and, for an item, its priority (omitted is standard). */
function toolbarKey(toolbar: Toolbar | undefined): string | undefined {
  return (
    toolbar && Object.keys(toolbar) + (toolbar.item?.priority ?? "standard")
  );
}

/** `{}` and `{alternating: false}` are the same declaration. */
function sameTable(left: Table | undefined, right: Table | undefined): boolean {
  if (!left || !right) return !left === !right;
  return (left.alternating ?? false) === (right.alternating ?? false);
}

function sameTableCell(
  left: TableCell | undefined,
  right: TableCell | undefined,
): boolean {
  if (!left || !right) return !left === !right;
  return left.column === right.column;
}

/** Absent fields mean their native defaults, so canonical and full forms compare equal. */
function sameSplit(left: Split | undefined, right: Split | undefined): boolean {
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
function sameSplitPane(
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
 * Rejects window drag, file drops and context menus on host kinds that cannot carry
 * them, then invalid window drag and file drop values, which only a View reaches.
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

const isObject = (value: unknown): value is object =>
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

/** The anchor token of a popover declaration, if it names its anchor by token. */
function anchorToken(layer: HostLayer | undefined): AnchorToken | undefined {
  if (!layer || !("popover" in layer)) return undefined;
  const { anchor } = layer.popover;
  return "target" in anchor ? anchor : undefined;
}

/** The wire declaration of `layer`, its anchor token resolved to the anchor's ID. */
function wireLayer(layer: HostLayer): Layer {
  if (!("popover" in layer)) return layer;
  const { anchor } = layer.popover;
  if (!("target" in anchor)) return { popover: { ...layer.popover, anchor } };
  // Menu renders its anchor in the same commit as its layer, and a destroyed anchor
  // keeps its ID, so a token without a created element is a component bug.
  const id = anchor.target?.id;
  if (id === undefined || id === null)
    throw new Error(
      "Dekto internal invariant: popover anchor token names no created host element",
    );
  return { popover: { ...layer.popover, anchor: { node: id } } };
}

// An untyped caller's null is no token: it reaches native, which rejects it.
const isToken = (link: unknown): link is AnchorToken => isObject(link);

/** Whether a combobox declaration is wire-ready: it names neither link by token. */
function literalLinks(
  links: HostCombobox | undefined,
): links is Combobox | undefined {
  return !(isToken(links?.list) || isToken(links?.button));
}

/** The wire links of `links`: a token becomes its element's ID, or is omitted without one. */
function wireCombobox(links: HostCombobox): Combobox {
  const wire: Combobox = {};
  for (const name of ["list", "button"] as const) {
    const link = links[name];
    // A literal is sent as given, so native still rejects a malformed one.
    const id = isToken(link) ? (link.target?.id ?? undefined) : link;
    if (id !== undefined) wire[name] = id;
  }
  return wire;
}

/**
 * A live popover layer anchored by token: the anchor ID native holds (null when the
 * declaration must be sent again) and this batch's create or patch props of the layer,
 * which the flush completes once every host element of the commit has an ID.
 */
interface AnchoredLayer {
  sent: number | null;
  created: Props | null;
  patched: PropsPatch | null;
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

/**
 * `declaration` without its undefined fields. Native refuses an undefined field it
 * reads, and update resets one, so create omits it as absent too.
 */
function definedFields<Declaration extends object>(
  declaration: Declaration | undefined,
): Partial<Declaration> {
  const fields: Partial<Declaration> = {};
  for (const [key, value] of Object.entries(declaration ?? {}))
    if (value !== undefined) Reflect.set(fields, key, value);
  return fields;
}

/** Native rejects press on the arrows-only leaf; report it before emission. */
export function validateStepper(props: HostProps): void {
  if (props.onPress) throw new TypeError("Stepper does not support onPress");
}

/** The IDs of the parents whose children `ops` edits. */
function editedParents(ops: readonly Op[]): Set<number> {
  const parents = new Set<number>();
  for (const op of ops)
    if (op.op === "append" || op.op === "insert" || op.op === "remove")
      parents.add(op.parent);
  return parents;
}

export function createEmitter(
  host: Host,
  fatal: (error: unknown) => void,
  isStopped: () => boolean,
  emitDeclarations: (ops: Op[]) => void = () => {},
) {
  let nextId = 65536;
  let ops: Op[] = [];
  const sliding = new Map<
    import("./shadow-tree.js").SliderNode,
    (value: number) => void
  >();
  // QuickJS hashes numeric IDs through float64 bits, clustering nearby integers.
  // Strings distribute well and, unlike a lifetime-indexed array, release dead IDs.
  const liveNodes = new Map<string, ChildNode>();
  const live = {
    get: (id: number) => liveNodes.get(String(id)),
    has: (id: number) => liveNodes.has(String(id)),
    values: () => liveNodes.values(),
  };
  const pendingScrolls = new Map<ElementNode, ListScrollRequest>();
  // The props each list declares at flush, for its rows and metadata. Queued before an
  // update's checks, because React edits a list's children before its own update. An
  // update that applied makes them the instance's props, so they differ only after a
  // refusal.
  const pendingLists = new Map<ElementNode, HostProps>();
  const committedRows = new Map<ElementNode, ListRows>();
  // A list sends at most one request per batch, after its rows and list patch.
  const pendingSelections = new Map<ElementNode, ListSelectionRequest>();
  // Core rejects a second request for one pane in a batch, so commands merge here.
  const pendingSplitPanes = new Map<ElementNode, SplitPaneCommand>();
  function bindSplitPane(instance: ElementNode): void {
    const handle = instance.props.splitPaneHandle;
    if (handle)
      handle.binding = {
        queue: (command) =>
          pendingSplitPanes.set(instance, {
            ...pendingSplitPanes.get(instance),
            ...command,
          }),
      };
  }
  function emitSplitPanes(): void {
    for (const [instance, { size, collapsed }] of pendingSplitPanes) {
      // Bindings exist only after create, and destroy drops the entry and binding.
      if (instance.id === null || !live.has(instance.id))
        throw new Error(
          "Dekto internal invariant: split pane command for a destroyed pane",
        );
      const id = nativeId(instance);
      if (size !== undefined)
        ops.push({
          op: "set_split_pane",
          id,
          size,
          ...(collapsed === undefined ? {} : { collapsed }),
        });
      else if (collapsed !== undefined)
        ops.push({ op: "set_split_pane", id, collapsed });
      else
        throw new Error("Dekto internal invariant: empty split pane command");
    }
    pendingSplitPanes.clear();
  }
  // Visited at every flush: one entry per open token-anchored menu, never per child.
  const anchored = new Map<ElementNode, AnchoredLayer>();
  // Token-anchored layers appended to a root in this commit, with their append order.
  // React places a portal nested in a new layer before that layer, so the outer layer
  // finds here, by token, the layers anchored inside it and is inserted before them.
  const placedLayers = new Map<
    AnchorToken,
    { layer: ElementNode; order: number }
  >();
  let placedOrder = 0;
  // Inputs whose combobox links name tokens: the links native holds, as a key.
  const linked = new Map<
    TextInputNode,
    { sent: string | null; created: TextInputNodeProps | null }
  >();
  function resolveLinks(): void {
    for (const [input, entry] of linked) {
      const wire = wireCombobox(input.props.combobox ?? {});
      const key = `${wire.list},${wire.button}`;
      if (entry.created) entry.created.combobox = wire;
      else if (entry.sent !== key)
        ops.push({
          op: "patch",
          id: nativeId(input),
          props: { combobox: { set: wire } },
        });
      entry.sent = key;
      entry.created = null;
    }
  }
  function resolveAnchors(): void {
    for (const [instance, entry] of anchored) {
      const layer = instance.props.layer;
      const token = anchorToken(layer);
      if (!layer || !token)
        throw new Error(
          "Dekto internal invariant: anchored layer lost its anchor token",
        );
      const id = token.target?.id ?? null;
      if (entry.created || entry.sent === null || entry.sent !== id) {
        // Throws on a token that names no created element, so `id` is not null below.
        const declaration = wireLayer(layer);
        if (entry.created) entry.created.layer = declaration;
        else if (entry.patched) entry.patched.layer = { set: declaration };
        else
          ops.push({
            op: "patch",
            id: nativeId(instance),
            props: { layer: { set: declaration } },
          });
      }
      entry.sent = id;
      entry.created = null;
      entry.patched = null;
    }
  }
  // Defer declarations until every child mutation and list-mode patch is queued.
  // Core validates run totals only after applying the complete atomic batch.
  function emitRows(): void {
    // The parents of this batch's child edits, found once and only for a refused update.
    let edited: Set<number> | null = null;
    for (const [instance, declared] of pendingLists) {
      // The list native holds: the previous one when this commit's update was refused.
      const list = instance.props.list;
      const ownsRows = list?.windowed || list?.selection;
      if (instance.props === declared) {
        if (ownsRows && declared.rows) sendRows(instance, declared.rows);
        continue;
      }
      // A refused update left native the list it had, which needs new rows, and may
      // hold metadata past them, only when its children changed.
      if (!(ownsRows || list?.row_metadata)) continue;
      edited ??= editedParents(ops);
      if (!edited.has(nativeId(instance))) continue;
      if (ownsRows)
        sendRows(
          instance,
          declared.rows ?? childRows(instance, committedRows.get(instance)),
        );
      dropMetadataPastRows(instance);
    }
    pendingLists.clear();
  }
  function sendRows(instance: ElementNode, rows: ListRows): void {
    const previous = committedRows.get(instance);
    if (
      previous &&
      previous.revision === rows.revision &&
      previous.count === rows.count &&
      previous.runs.length === rows.runs.length &&
      previous.runs.every((run, index) => {
        const next = rows.runs[index];
        return next?.start === run.start && next.count === run.count;
      })
    )
      return;
    ops.push({
      op: "list_rows",
      id: nativeId(instance),
      revision: rows.revision,
      count: rows.count,
      mounted: rows.runs,
      ...((previous?.revision ?? 0) !== rows.revision && rows.splices.length > 0
        ? { splices: [...rows.splices] }
        : {}),
    });
    committedRows.set(instance, rows);
  }
  /**
   * After a refused update that edited the children: the metadata native holds past
   * the rows the list now has (the logical count of a windowed list, after this
   * batch's rows, else its attached children) is dropped, as core requires. Nothing
   * records the smaller table: React unmounts a list whose update threw in its next
   * commit (a class boundary that catches deletes its children; else the root goes).
   */
  function dropMetadataPastRows(instance: ElementNode): void {
    const list = instance.props.list;
    if (!list?.row_metadata) return;
    const { row_metadata: held, ...rest } = list;
    let count = 0;
    if (list.windowed) count = committedRows.get(instance)?.count ?? 0;
    else
      for (let child = instance.first; child; child = child.next)
        if (child.attached) count++;
    // Native's table is strictly increasing, so only its last entry can be past.
    if ((held.at(-1)?.index ?? -1) < count) return;
    const kept = held.filter((entry) => entry.index < count);
    const repaired = kept.length > 0 ? { ...rest, row_metadata: kept } : rest;
    ops.push({
      op: "patch",
      id: nativeId(instance),
      props: { list: { set: repaired } },
    });
  }
  /** The rows of a list's attached children, replacing every row `previous` had. */
  function childRows(
    instance: ElementNode,
    previous: ListRows | undefined,
  ): ListRows {
    let count = 0;
    for (let child = instance.first; child; child = child.next)
      if (child.attached) count++;
    // Without a commit since its row space started, native holds revision 0 and no rows.
    const from = previous ?? { revision: 0, count: 0 };
    return {
      revision: from.revision + 1,
      count,
      runs: count === 0 ? [] : [{ start: 0, count }],
      splices: [{ at: 0, remove: from.count, insert: count }],
    };
  }
  function emitSelections(): void {
    for (const [instance, request] of pendingSelections)
      ops.push({
        op: "set_list_selection",
        id: nativeId(instance),
        expected_revision: request.expected_revision,
        ranges: request.ranges.map(({ start, count }) => ({ start, count })),
        ...(request.anchor === undefined ? {} : { anchor: request.anchor }),
        ...(request.cursor === undefined ? {} : { cursor: request.cursor }),
      });
    pendingSelections.clear();
  }
  function detach(child: ChildNode): void {
    if (child.attached) {
      if (!child.parent)
        throw new Error(
          "Dekto internal invariant: attached node has no parent",
        );
      ops.push({
        op: "remove",
        parent: nativeId(child.parent),
        child: nativeId(child),
      });
      child.attached = false;
    }
  }
  /**
   * Creates `instance` and its subtree. Returns the earliest layer appended to a root
   * in this commit whose anchor is created inside that subtree, or null.
   */
  function create(instance: ChildNode): ElementNode | null {
    if (instance.id !== null) return null;
    let enclosed: { layer: ElementNode; order: number } | undefined;
    type Work =
      | { kind: "create"; instance: ChildNode }
      | { kind: "attach"; parent: ParentNode; child: ChildNode };
    const pending: Work[] = [{ kind: "create", instance }];
    while (pending.length) {
      const work = pending.pop();
      if (!work)
        throw new Error("Dekto internal invariant: empty creation work");
      if (work.kind === "attach") {
        ops.push({
          op: "append",
          parent: nativeId(work.parent),
          child: nativeId(work.child),
        });
        work.child.attached = true;
        continue;
      }
      const current = work.instance;
      if (current.id !== null) continue;
      if (!Number.isSafeInteger(nextId))
        throw new Error("Dekto identity space exhausted; restart runtime");
      const props: TextInputNodeProps & Props & TextNodeProps = {};
      if (current.type !== "Raw") {
        const focusGroup = normalizeFocusGroup(
          current.type,
          current.props.focusGroup,
        );
        if (focusGroup) props.focus_group = focusGroup;
        const focusEntry = focusEntryOf(current.type, current.props.focusEntry);
        if (focusEntry !== undefined) props.focus_entry = focusEntry;
        const token = current.props.anchor;
        if (token) {
          token.target = current;
          const placed = placedLayers.get(token);
          if (placed && (!enclosed || placed.order < enclosed.order))
            enclosed = placed;
        }
        if (Object.keys(current.style).length) props.style = current.style;
        if (Object.keys(current.hoverStyle).length)
          props.hover_style = current.hoverStyle;
        if (Object.keys(current.focusStyle).length)
          props.focus_style = current.focusStyle;
        if (Object.keys(current.pressedStyle).length)
          props.pressed_style = current.pressedStyle;
        if (Object.keys(current.selectedStyle).length)
          props.selected_style = current.selectedStyle;
        if (Object.keys(current.inactiveStyle).length)
          props.inactive_style = current.inactiveStyle;
        if (current.props.focusable) props.focusable = true;
        if (current.accessibility) props.accessibility = current.accessibility;
        if (current.type === "TextInput") {
          props.focusable = focusableOf(current.type, current.props);
          if (current.controlled) {
            // Mode is fixed by the props the instance was created with.
            const value = inputValue(current) ?? current.native.text;
            props.value = value;
            current.native = initialNative(value);
            if (
              process.env.NODE_ENV !== "production" &&
              current.props.defaultValue !== undefined
            )
              console.warn(
                "TextInput: defaultValue is ignored when value is set",
              );
          } else if (current.props.defaultValue !== undefined)
            props.default_value = inputText(
              current,
              current.props.defaultValue,
            );
          if (current.props.placeholder !== undefined)
            props.placeholder = inputText(current, current.props.placeholder);
          const links = current.props.combobox;
          if (!literalLinks(links))
            linked.set(current, { sent: null, created: props });
          else if (links) props.combobox = links;
          if (current.props.multiline)
            props.multiline = current.props.multiline;
          if (current.props.editable !== undefined)
            props.editable = current.props.editable;
          if (current.props.maxLength !== undefined)
            props.max_length_utf16 = current.props.maxLength;
          if (current.props.onChangeText) props.change_text = true;
          if (current.props.onSubmit) props.submit = true;
        }
        if (current.type === "Text") {
          if (current.props.numberOfLines !== undefined)
            props.number_of_lines = current.props.numberOfLines;
          if (current.props.ellipsizeMode !== undefined)
            props.ellipsize_mode = current.props.ellipsizeMode;
        }
        if (current.type === "Text" && current.props.selectable)
          props.selectable = true;
        if (pressable(current.props)) props.press = true;
        if (current.type === "View") {
          if (current.props.windowDrag) props.window_drag = true;
          if (current.props.onFileDrop) props.drop = { files: true };
          if (Object.keys(current.dropStyle).length)
            props.drop_style = current.dropStyle;
        }
        if (current.props.onContextMenu) props.context_menu = true;
        if (current.hidden || declaredHidden(current.props, current.style))
          props.hidden = true;
        if (current.type === "View" && current.props.list)
          props.list = current.props.list;
        if (current.props.split) props.split = current.props.split;
        if (current.props.splitPane) props.split_pane = current.props.splitPane;
        if (current.props.outlineRow)
          props.outline_row = current.props.outlineRow;
        if (current.props.table) props.table = current.props.table;
        if (current.props.tableCell) props.table_cell = current.props.tableCell;
        if (current.props.chevron) props.chevron = current.props.chevron;
        if (current.props.toolbar) props.toolbar = current.props.toolbar;
        const layer = current.type === "View" ? current.props.layer : undefined;
        if (layer) {
          if (anchorToken(layer))
            anchored.set(current, {
              sent: null,
              created: props,
              patched: null,
            });
          else props.layer = wireLayer(layer);
          if (
            process.env.NODE_ENV !== "production" &&
            !current.accessibility?.label &&
            // A passive popup (ComboBox's list) is no dialog or menu to name.
            !("popover" in layer && layer.popover.navigation === "none")
          )
            console.warn(
              "sheet" in layer
                ? "Sheet: set accessibilityLabel so assistive technology can name the sheet"
                : !("popover" in layer)
                  ? "Modal: set accessibilityLabel so assistive technology can name the dialog"
                  : // Menu declares menu navigation and Popover tab navigation.
                    layer.popover.navigation === "tab"
                    ? "Popover: set accessibilityLabel so assistive technology can name the popover"
                    : "Menu: set accessibilityLabel so assistive technology can name the menu",
            );
        }
        const scroll = current.props.scroll ?? "none";
        if (current.type === "View" && scroll !== "none") props.scroll = scroll;
      }
      // TextInput-only text keys are never set for other kinds; drop them from the
      // shared declaration type so a Slider's numeric `value` cannot meet a string.
      const {
        value: _inputValue,
        default_value: _inputDefault,
        ...common
      } = props;
      if (current.type === "Slider" || current.type === "Stepper")
        warnNumeric(current, current.props);
      const slider =
        current.type === "Slider" ? definedFields(current.props.slider) : {};
      const { default_value: _sliderDefault, ...sliderControlled } = slider;
      const stepper =
        current.type === "Stepper" ? definedFields(current.props.stepper) : {};
      const { default_value: _stepperDefault, ...stepperDeclaration } = stepper;
      if (
        process.env.NODE_ENV !== "production" &&
        current.type === "Stepper" &&
        !current.accessibility?.label
      )
        console.warn(
          `${warningName(current.type, current.props)}: set accessibilityLabel so assistive technology can name it`,
        );
      const kind: Kind =
        current.type === "Slider"
          ? {
              slider: {
                ...common,
                ...(current.controlled ? sliderControlled : slider),
                ...(current.controlled
                  ? {
                      value:
                        current.props.slider?.value ?? current.native.value,
                    }
                  : {
                      default_value:
                        current.props.slider?.default_value ??
                        current.props.slider?.min ??
                        0,
                    }),
                focusable: focusableOf(current.type, current.props),
              },
            }
          : current.type === "ActivityIndicator"
            ? {
                activity_indicator: {
                  ...props,
                  ...(current.props.animating === undefined
                    ? {}
                    : { animating: current.props.animating }),
                },
              }
            : current.type === "Image"
              ? {
                  image: {
                    ...props,
                    source: { request: current.request, value: current.source },
                    ...(current.props.resizeMode === undefined
                      ? {}
                      : { resize_mode: current.props.resizeMode }),
                    ...(current.props.onLoadStart ? { load_start: true } : {}),
                    ...(current.props.onLoad ? { load: true } : {}),
                    ...(current.props.onError ? { error: true } : {}),
                  },
                }
              : current.type === "Raw"
                ? { raw: current.hidden ? "" : current.text }
                : current.type === "TextInput"
                  ? { text_input: props }
                  : current.type === "Text"
                    ? { text: props }
                    : current.type === "Stepper"
                      ? {
                          stepper: {
                            ...common,
                            // Controlled mode keeps the value and never sends a
                            // conflicting default.
                            ...(current.controlled
                              ? stepperDeclaration
                              : stepper),
                            focusable: focusableOf(current.type, current.props),
                          },
                        }
                      : { view: props };
      // The ID is the last thing given, so a throw above leaves no node that a later
      // `remove` would destroy while native never had it.
      current.id = nextId++;
      liveNodes.set(String(current.id), current);
      ops.push({
        op: "create",
        id: nativeId(current),
        kind,
      });
      if (current.type === "View" && current.props.rows)
        pendingLists.set(current, current.props);
      if (current.type === "View" && current.props.listSelectionRequest)
        pendingSelections.set(current, current.props.listSelectionRequest);
      if (current.type === "View") bindSplitPane(current);
      if (current.type === "View" && current.props.scrollMailbox) {
        current.props.scrollMailbox.binding = {
          queue: (command) => pendingScrolls.set(current, command),
        };
      }
      // An explicit stack keeps deep declarative trees off the interpreter stack.
      if (current.type === "Raw") continue;
      for (let child = current.last; child; child = child.previous) {
        pending.push({ kind: "attach", parent: current, child });
        pending.push({ kind: "create", instance: child });
      }
    }
    return enclosed?.layer ?? null;
  }
  function place(
    parent: ParentNode,
    child: ChildNode,
    before: ChildNode | null = null,
  ): void {
    if (before && (before.parent !== parent || !before.attached))
      throw new Error(
        "Dekto internal invariant: insertion anchor is not attached",
      );
    detach(child);
    link(parent, child, before);
    // Render-phase parents are assembled by appendInitialChild, never emitted.
    const enclosed = create(child);
    const layer =
      parent.type === "Root" && child.type === "View"
        ? child.props.layer
        : undefined;
    // A new layer holding the anchor of a layer appended earlier in this commit goes
    // before it: native rejects an anchor inside a later layer. A single layer, or one
    // opened in a later commit than its anchor's layer, is appended as React asks.
    const at =
      before ??
      (layer && enclosed?.parent === parent && enclosed.attached
        ? enclosed
        : null);
    if (at !== before) link(parent, child, at);
    ops.push(
      at
        ? {
            op: "insert",
            parent: nativeId(parent),
            child: nativeId(child),
            before: nativeId(at),
          }
        : { op: "append", parent: nativeId(parent), child: nativeId(child) },
    );
    child.attached = true;
    const token = anchorToken(layer);
    if (token && child.type === "View")
      placedLayers.set(token, { layer: child, order: placedOrder++ });
  }
  function remove(_parent: ParentNode, child: ChildNode): void {
    detach(child);
    unlink(child);
    if (child.id !== null) ops.push({ op: "destroy", id: nativeId(child) });
    const pending = [child];
    while (pending.length) {
      const current = pending.pop();
      if (!current)
        throw new Error("Dekto internal invariant: empty traversal");
      if (current.id !== null) liveNodes.delete(String(current.id));
      if (current.type !== "Raw") {
        if (current.props.scrollMailbox)
          current.props.scrollMailbox.binding = null;
        pendingScrolls.delete(current);
        anchored.delete(current);
        if (current.type === "TextInput") linked.delete(current);
        const token = anchorToken(current.props.layer);
        if (token && placedLayers.get(token)?.layer === current)
          placedLayers.delete(token);
        pendingLists.delete(current);
        committedRows.delete(current);
        pendingSelections.delete(current);
        if (current.props.splitPaneHandle)
          current.props.splitPaneHandle.binding = null;
        pendingSplitPanes.delete(current);
      }
      if (current.type === "Slider") sliding.delete(current);
      if (current.type === "Raw") continue;
      for (
        let descendant = current.first;
        descendant;
        descendant = descendant.next
      )
        pending.push(descendant);
    }
  }
  function visibility(instance: ChildNode, hidden: boolean): void {
    if (instance.hidden === hidden) return;
    instance.hidden = hidden;
    if (instance.id === null) return;
    if (instance.type === "Raw")
      ops.push({
        op: "text",
        id: nativeId(instance),
        text: hidden ? "" : instance.text,
      });
    else
      ops.push({
        op: "patch",
        id: nativeId(instance),
        props: {
          hidden: {
            set: hidden || declaredHidden(instance.props, instance.style),
          },
        },
      });
  }
  function update(
    instance: ElementNode,
    type: string,
    _old: HostProps,
    declared: HostProps,
  ): void {
    const props =
      instance.type === "TextInput" ? inputProps(declared) : declared;
    // The two changes made before the checks, which can throw, because each serves
    // this commit's other ops even when the element's own update is refused. A popover
    // resolves its anchor through the token at flush, so the token must name this
    // element, which exists. React has already placed, removed and moved this list's
    // rows, and core applies those edits only with the rows and metadata that fit them.
    if (props.anchor && props.anchor !== instance.props.anchor)
      props.anchor.target = instance;
    if (
      instance.type === "View" &&
      instance.id !== null &&
      (props.list || instance.props.list)
    )
      pendingLists.set(instance, props);
    if (instance.type === "Text" && props.scroll !== undefined)
      throw new TypeError("Text cannot scroll; wrap it in a ScrollView");
    if (instance.type === "ActivityIndicator") validateIndicator(props);
    if (instance.type === "Stepper") validateStepper(props);
    if (instance.type === "TextInput") validateInputText(props);
    validateRole(instance.type, props);
    focusEntryOf(instance.type, props.focusEntry);
    validateDragDropAndContextMenu(instance.type, props);
    validateKindProps(instance.type, props, KIND_ONLY.structure);
    // Only the internal layer host types carry a layer, and React never changes a
    // fiber's host type in place; `type` names the layer type, `instance.type` View.
    if ((props.layer === undefined) !== (instance.props.layer === undefined))
      throw new TypeError(
        `${instance.type} cannot carry layer; render a Modal instead`,
      );
    if (props.layer !== undefined) validateLayer(type, props.layer);
    // Computed with the checks, before this update changes any other state: it throws
    // for a value native would refuse, and a boundary above must find nothing
    // half-applied.
    const accessibility = accessibilityDeclaration(props);
    const accessibilityChanged = !accessibilityEqual(
      accessibility,
      instance.accessibility,
    );
    const outlineRowChanged = !sameOutlineRow(
      props.outlineRow,
      instance.props.outlineRow,
    );
    const tableChanged = !sameTable(props.table, instance.props.table);
    const tableCellChanged = !sameTableCell(
      props.tableCell,
      instance.props.tableCell,
    );
    const chevronChanged =
      chevronKey(props.chevron) !== chevronKey(instance.props.chevron);
    const toolbarChanged =
      toolbarKey(props.toolbar) !== toolbarKey(instance.props.toolbar);
    const splitChanged = !sameSplit(props.split, instance.props.split);
    const splitPaneChanged = !sameSplitPane(
      props.splitPane,
      instance.props.splitPane,
    );
    const previousHandle = instance.props.splitPaneHandle;
    const focusGroup = normalizeFocusGroup(instance.type, props.focusGroup);
    const oldFocusGroup = normalizeFocusGroup(
      instance.type,
      instance.props.focusGroup,
    );
    const focusGroupChanged =
      focusGroup?.orientation !== oldFocusGroup?.orientation ||
      focusGroup?.wrap !== oldFocusGroup?.wrap ||
      focusGroup?.activation !== oldFocusGroup?.activation ||
      columnsOf(focusGroup) !== columnsOf(oldFocusGroup);
    const focusEntry = focusEntryOf(instance.type, props.focusEntry);
    const focusEntryChanged = focusEntry !== instance.props.focusEntry;
    const layerChanged = !equalLayer(props.layer, instance.props.layer);
    const baseChanged = instance.props.style !== props.style;
    const style = baseChanged
      ? normalizeStyle(props.style, instance.type)
      : instance.style;
    // Overlays complete padding, margin and flex from the base style, so a new base
    // re-normalizes them too.
    const dropStyle =
      baseChanged || instance.props.dropStyle !== props.dropStyle
        ? normalizeOverlay(
            props.style,
            props.dropStyle,
            instance.type,
            "dropStyle",
          )
        : instance.dropStyle;
    const dropStyleChanged = !stylesEqual(dropStyle, instance.dropStyle);
    const windowDragChanged = instance.props.windowDrag !== props.windowDrag;
    const dropChanged =
      Boolean(props.onFileDrop) !== Boolean(instance.props.onFileDrop);
    const hoverStyle =
      baseChanged || instance.props.hoverStyle !== props.hoverStyle
        ? normalizeOverlay(
            props.style,
            props.hoverStyle,
            instance.type,
            "hoverStyle",
          )
        : instance.hoverStyle;
    const focusStyle =
      baseChanged || instance.props.focusStyle !== props.focusStyle
        ? normalizeOverlay(
            props.style,
            props.focusStyle,
            instance.type,
            "focusStyle",
          )
        : instance.focusStyle;
    const pressedStyle =
      baseChanged || instance.props.pressedStyle !== props.pressedStyle
        ? normalizeOverlay(
            props.style,
            props.pressedStyle,
            instance.type,
            "pressedStyle",
          )
        : instance.pressedStyle;
    const selectedStyle =
      baseChanged || instance.props.selectedStyle !== props.selectedStyle
        ? selectedOverlay(props, instance.type)
        : instance.selectedStyle;
    const selectedChanged =
      selectedStyle !== instance.selectedStyle &&
      !stylesEqual(selectedStyle, instance.selectedStyle);
    const inactiveStyle =
      baseChanged || instance.props.inactiveStyle !== props.inactiveStyle
        ? inactiveOverlay(props, instance.type)
        : instance.inactiveStyle;
    const inactiveChanged =
      inactiveStyle !== instance.inactiveStyle &&
      !stylesEqual(inactiveStyle, instance.inactiveStyle);
    const styleChanged =
      style !== instance.style && !stylesEqual(style, instance.style);
    const hoverChanged =
      hoverStyle !== instance.hoverStyle &&
      !stylesEqual(hoverStyle, instance.hoverStyle);
    const focusChanged =
      focusStyle !== instance.focusStyle &&
      !stylesEqual(focusStyle, instance.focusStyle);
    const pressedChanged =
      pressedStyle !== instance.pressedStyle &&
      !stylesEqual(pressedStyle, instance.pressedStyle);
    const focusableChanged =
      props.focusable !== instance.props.focusable &&
      focusableOf(instance.type, props) !==
        focusableOf(instance.type, instance.props);
    const pressChanged = pressable(props) !== pressable(instance.props);
    validateTextLines(instance.type, props);
    const numberOfLinesChanged =
      props.numberOfLines !== instance.props.numberOfLines;
    const ellipsizeModeChanged =
      (props.ellipsizeMode ?? "tail") !==
      (instance.props.ellipsizeMode ?? "tail");
    const selectableChanged =
      instance.type === "Text" &&
      Boolean(props.selectable) !== Boolean(instance.props.selectable);
    const contextMenuChanged =
      Boolean(props.onContextMenu) !== Boolean(instance.props.onContextMenu);
    const hidden = declaredHidden(props, style);
    const hiddenChanged =
      hidden !== declaredHidden(instance.props, instance.style);
    const scroll = props.scroll ?? "none";
    const list = props.list;
    const previousList = instance.props.list;
    // As at create, only a View declares `list` and `scroll`; other kinds ignore both.
    const listChanged =
      list !== previousList &&
      instance.type === "View" &&
      (list?.axis !== previousList?.axis ||
        list?.item_extent !== previousList?.item_extent ||
        list?.estimated_item_extent !== previousList?.estimated_item_extent ||
        list?.overscan !== previousList?.overscan ||
        list?.windowed !== previousList?.windowed ||
        list?.reorder !== previousList?.reorder ||
        list?.outline !== previousList?.outline ||
        !sameSelectionConfig(list?.selection, previousList?.selection) ||
        !sameRowMetadata(list?.row_metadata, previousList?.row_metadata));
    const scrollChanged =
      instance.type === "View" && scroll !== (instance.props.scroll ?? "none");
    const inputPatch: PropsPatch = {};
    if (
      instance.type === "ActivityIndicator" &&
      (props.animating ?? true) !== (instance.props.animating ?? true)
    ) {
      inputPatch.animating =
        props.animating === undefined ? "reset" : { set: props.animating };
    }
    // A request is checked against the limit in force when it applies, so it goes
    // before a patch that lowers the limit and after one that raises or removes it.
    let requestFirst = false;
    if (instance.type === "TextInput") {
      if (
        process.env.NODE_ENV !== "production" &&
        !instance.modeWarned &&
        (props.value !== undefined) !== instance.controlled
      ) {
        // Once per input: a mismatched parent re-renders it on every keystroke.
        instance.modeWarned = true;
        console.warn(
          "TextInput: switching between value and defaultValue needs a remount (change its key)",
        );
      }
      requestFirst =
        props.maxLength !== undefined &&
        (instance.props.maxLength === undefined ||
          props.maxLength < instance.props.maxLength);
      // TextInput keys its host element on the mode, so only a host element used
      // directly can get here; native would reject the patch as `input_mode`.
      if (!props.multiline !== !instance.props.multiline)
        throw new TypeError(
          "TextInput cannot switch multiline mode; change its key to remount it",
        );
      if (
        props.multiline &&
        instance.props.multiline &&
        !multilineEqual(props.multiline, instance.props.multiline)
      )
        inputPatch.multiline = { set: props.multiline };
      // Token links are compared and sent at flush, once their elements have IDs.
      if (!literalLinks(props.combobox)) {
        // An input not yet created registers at create, with its create props.
        if (instance.id !== null && !linked.has(instance))
          linked.set(instance, { sent: null, created: null });
      } else if (
        linked.delete(instance) ||
        !props.combobox !== !instance.props.combobox ||
        props.combobox?.list !== instance.props.combobox?.list ||
        props.combobox?.button !== instance.props.combobox?.button
      )
        inputPatch.combobox = props.combobox
          ? { set: props.combobox }
          : "reset";
      if (props.placeholder !== instance.props.placeholder)
        inputPatch.placeholder =
          props.placeholder === undefined
            ? "reset"
            : { set: inputText(instance, props.placeholder) };
      if (props.editable !== instance.props.editable)
        inputPatch.editable =
          props.editable === undefined ? "reset" : { set: props.editable };
      if (props.maxLength !== instance.props.maxLength)
        inputPatch.max_length_utf16 =
          props.maxLength === undefined ? "reset" : { set: props.maxLength };
      if (Boolean(props.onChangeText) !== Boolean(instance.props.onChangeText))
        inputPatch.change_text = { set: Boolean(props.onChangeText) };
      if (Boolean(props.onSubmit) !== Boolean(instance.props.onSubmit))
        inputPatch.submit = { set: Boolean(props.onSubmit) };
    }
    if (instance.type === "Slider") {
      warnNumeric(instance, props);
      const previous = instance.props.slider ?? {};
      const next = props.slider ?? {};
      for (const key of ["min", "max", "step", "default_value"] as const)
        if (next[key] !== previous[key])
          inputPatch[key] =
            next[key] === undefined ? "reset" : { set: next[key] };
      for (const key of ["disabled", "value_change", "slide"] as const)
        if (next[key] !== previous[key])
          inputPatch[key] =
            next[key] === undefined ? "reset" : { set: next[key] };
      for (const key of ["track_color", "fill_color", "thumb_color"] as const)
        if (JSON.stringify(next[key]) !== JSON.stringify(previous[key]))
          inputPatch[key] =
            next[key] === undefined ? "reset" : { set: next[key] };
    }
    if (instance.type === "Stepper") {
      warnNumeric(instance, props);
      const previous = instance.props.stepper ?? {};
      const next = props.stepper ?? {};
      for (const key of ["min", "max", "step", "default_value"] as const)
        if (next[key] !== previous[key])
          inputPatch[key] =
            next[key] === undefined ? "reset" : { set: next[key] };
      for (const key of [
        "wraps",
        "autorepeat",
        "disabled",
        "value_change",
      ] as const)
        if (next[key] !== previous[key])
          inputPatch[key] =
            next[key] === undefined ? "reset" : { set: next[key] };
    }
    if (instance.type === "Image") {
      const source = validateImageProps(props, {
        dropStyle,
        style,
        hoverStyle,
        focusStyle,
        pressedStyle,
        selectedStyle,
        inactiveStyle,
      });
      const previous = instance.source;
      if (
        source.bundle !== previous.bundle ||
        source.file !== previous.file ||
        source.data !== previous.data ||
        source.dropped !== previous.dropped
      ) {
        const request = instance.request + 1;
        if (!Number.isSafeInteger(request))
          throw new Error("Image request space exhausted; restart runtime");
        instance.request = request;
        instance.source = source;
        inputPatch.source = { set: { request, value: source } };
      }
      if (
        (props.resizeMode ?? "contain") !==
        (instance.props.resizeMode ?? "contain")
      )
        inputPatch.resize_mode = { set: props.resizeMode ?? "contain" };
      if (Boolean(props.onLoadStart) !== Boolean(instance.props.onLoadStart))
        inputPatch.load_start = { set: Boolean(props.onLoadStart) };
      if (Boolean(props.onLoad) !== Boolean(instance.props.onLoad))
        inputPatch.load = { set: Boolean(props.onLoad) };
      if (Boolean(props.onError) !== Boolean(instance.props.onError))
        inputPatch.error = { set: Boolean(props.onError) };
    }
    // These state changes come after every check above that can throw, so a refused
    // update leaves the row space mode and the selection request as they were.
    // Native drops a non-windowed list's row space with its selection.
    if (
      list?.windowed !== previousList?.windowed ||
      (!list?.windowed &&
        (list?.selection === undefined) !==
          (previousList?.selection === undefined))
    )
      committedRows.delete(instance);
    if (instance.type === "View" && instance.id !== null) {
      if (props.listSelectionRequest)
        pendingSelections.set(instance, props.listSelectionRequest);
      else pendingSelections.delete(instance);
    }
    instance.props = props;
    if (props.splitPaneHandle !== previousHandle && instance.id !== null) {
      if (previousHandle) previousHandle.binding = null;
      bindSplitPane(instance);
    }
    // A token-anchored layer sends its declaration at flush, with the anchor resolved.
    let entry = anchored.get(instance);
    if (instance.id !== null && anchorToken(props.layer)) {
      if (!entry) {
        entry = { sent: null, created: null, patched: null };
        anchored.set(instance, entry);
      }
      if (layerChanged) entry.sent = null;
    } else if (entry) {
      anchored.delete(instance);
      entry = undefined;
    }
    const request =
      instance.type === "TextInput"
        ? inputRequest(instance)
        : instance.type === "Slider" || instance.type === "Stepper"
          ? numericRequest(instance)
          : undefined;
    if (request && requestFirst) ops.push(request);
    instance.style = style;
    instance.dropStyle = dropStyle;
    instance.hoverStyle = hoverStyle;
    instance.focusStyle = focusStyle;
    instance.pressedStyle = pressedStyle;
    instance.selectedStyle = selectedStyle;
    instance.inactiveStyle = inactiveStyle;
    instance.accessibility = accessibility;
    if (
      instance.id !== null &&
      (windowDragChanged ||
        dropChanged ||
        dropStyleChanged ||
        styleChanged ||
        hoverChanged ||
        focusChanged ||
        focusableChanged ||
        pressedChanged ||
        selectedChanged ||
        inactiveChanged ||
        pressChanged ||
        contextMenuChanged ||
        selectableChanged ||
        numberOfLinesChanged ||
        ellipsizeModeChanged ||
        hiddenChanged ||
        scrollChanged ||
        listChanged ||
        focusGroupChanged ||
        focusEntryChanged ||
        splitChanged ||
        splitPaneChanged ||
        outlineRowChanged ||
        tableChanged ||
        tableCellChanged ||
        chevronChanged ||
        toolbarChanged ||
        layerChanged ||
        accessibilityChanged ||
        Object.keys(inputPatch).length > 0)
    ) {
      const patch: PropsPatch = { ...inputPatch };
      if (windowDragChanged)
        patch.window_drag = props.windowDrag ? { set: true } : "reset";
      if (dropChanged)
        patch.drop = props.onFileDrop ? { set: { files: true } } : "reset";
      if (dropStyleChanged)
        patch.drop_style = Object.keys(dropStyle).length
          ? { set: dropStyle }
          : "reset";
      if (focusGroupChanged)
        patch.focus_group = focusGroup ? { set: focusGroup } : "reset";
      if (focusEntryChanged)
        patch.focus_entry =
          focusEntry === undefined ? "reset" : { set: focusEntry };
      if (styleChanged)
        patch.style = Object.keys(style).length ? { set: style } : "reset";
      if (hoverChanged)
        patch.hover_style = Object.keys(hoverStyle).length
          ? { set: hoverStyle }
          : "reset";
      if (focusChanged)
        patch.focus_style = Object.keys(focusStyle).length
          ? { set: focusStyle }
          : "reset";
      if (focusableChanged)
        patch.focusable = { set: focusableOf(instance.type, props) };
      if (pressedChanged)
        patch.pressed_style = Object.keys(pressedStyle).length
          ? { set: pressedStyle }
          : "reset";
      if (selectedChanged)
        patch.selected_style = Object.keys(selectedStyle).length
          ? { set: selectedStyle }
          : "reset";
      if (inactiveChanged)
        patch.inactive_style = Object.keys(inactiveStyle).length
          ? { set: inactiveStyle }
          : "reset";
      if (pressChanged) patch.press = { set: pressable(props) };
      if (numberOfLinesChanged)
        patch.number_of_lines =
          props.numberOfLines === undefined
            ? "reset"
            : { set: props.numberOfLines };
      if (ellipsizeModeChanged)
        patch.ellipsize_mode =
          props.ellipsizeMode === undefined
            ? "reset"
            : { set: props.ellipsizeMode };
      if (selectableChanged)
        patch.selectable = props.selectable ? { set: true } : "reset";
      if (contextMenuChanged)
        patch.context_menu = props.onContextMenu ? { set: true } : "reset";
      if (hiddenChanged) patch.hidden = { set: instance.hidden || hidden };
      if (listChanged) patch.list = list ? { set: list } : "reset";
      if (splitChanged)
        patch.split = props.split ? { set: props.split } : "reset";
      if (splitPaneChanged)
        patch.split_pane = props.splitPane ? { set: props.splitPane } : "reset";
      if (outlineRowChanged)
        patch.outline_row = props.outlineRow
          ? { set: props.outlineRow }
          : "reset";
      if (tableChanged)
        patch.table = props.table ? { set: props.table } : "reset";
      if (tableCellChanged)
        patch.table_cell = props.tableCell ? { set: props.tableCell } : "reset";
      if (chevronChanged)
        patch.chevron = props.chevron ? { set: props.chevron } : "reset";
      if (toolbarChanged)
        patch.toolbar = props.toolbar ? { set: props.toolbar } : "reset";
      if (entry) entry.patched = patch;
      else if (layerChanged && props.layer)
        patch.layer = { set: wireLayer(props.layer) };
      if (scrollChanged)
        patch.scroll = scroll === "none" ? "reset" : { set: scroll };
      if (accessibilityChanged)
        patch.accessibility = accessibility ? { set: accessibility } : "reset";
      ops.push({ op: "patch", id: nativeId(instance), props: patch });
    }
    if (request && !requestFirst) ops.push(request);
  }
  function flush(): void {
    placedLayers.clear();
    placedOrder = 0;
    emitDeclarations(ops);
    resolveAnchors();
    resolveLinks();
    emitRows();
    emitSelections();
    emitSplitPanes();
    for (const [instance, command] of pendingScrolls) {
      if (instance.id !== null && live.has(instance.id) && instance.attached)
        ops.push({ op: "scroll_list", id: nativeId(instance), ...command });
    }
    pendingScrolls.clear();
    const batch = ops;
    ops = [];
    if (!isStopped() && batch.length) {
      try {
        host.commit({ version: PROTOCOL_VERSION, ops: batch });
      } catch (error) {
        // The batch still goes to native, which stops the session as it refuses it;
        // only what the app is told changes.
        fatal(
          batch.length > MAX_OPS
            ? new RangeError(
                `one commit needs ${batch.length} native operations; native takes ${MAX_OPS}. Use a windowed List`,
              )
            : error,
        );
      }
    }
  }
  return {
    live,
    sliding,
    place,
    remove,
    visibility,
    update,
    flush,
    updateText(instance: RawNode, value: string): void {
      // Before anything changes, so a boundary above catches a refusal: this commit's
      // other changes go out without this text, then the fallback's commit.
      const text = boundedText(value, "Text");
      instance.text = text;
      if (instance.id !== null && !instance.hidden)
        ops.push({ op: "text", id: nativeId(instance), text });
    },
  };
}

/** Absent policy fields mean their native defaults. */
function sameSelectionConfig(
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
function sameRowMetadata(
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
function equalLayer(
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
