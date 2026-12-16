import type { ReactNode } from "react";
import {
  accessibilityDeclaration,
  type HostAccessibilityProps,
} from "./accessibility.js";
import type { ScrollViewHandle } from "./components.js";
import type {
  ContextMenuRequestEvent,
  FileDropEvent,
  LayoutProps,
} from "./events.js";
import type { FocusProps, PressFocusable } from "./focus-props.js";
import type { ListSplice, ListWindow } from "./list-diff.js";
import type {
  Accessibility,
  ChangeTextEvent,
  Combobox,
  Layer,
  ListConfig,
  ListRun,
  Multiline,
  PopoverLayer,
  Scroll,
  Style,
  TextSelection,
} from "./protocol.js";
import type { StyleInput, TextStyle, ViewStyle } from "./style.js";

/** Committed logical order and the mounted child-to-index declaration. */
export interface ListRows {
  count: number;
  revision: number;
  runs: ListRun[];
  splices: readonly ListSplice[];
}

/** A conditional selection replacement; the emitter adds the list's ID at flush. */
export interface ListSelectionRequest {
  readonly expected_revision: number;
  readonly ranges: readonly {
    readonly start: number;
    readonly count: number;
  }[];
  readonly anchor?: number;
  readonly cursor?: number;
}

/** A native range request: a window over the order named by `revision`. */
export interface ListRangeRequest extends ListWindow {
  readonly revision: number;
}

/** One pane as the last `split_change` reported it. */
export interface SplitPaneState {
  /**
   * The pane's own size in points, within its range: what a person, the app or the first
   * layout gave it, also while a window without room for it draws it smaller, or one with
   * room to spare larger. For a collapsed pane, the size it returns to.
   */
  readonly size: number;
  readonly collapsed: boolean;
}

/** A `set_split_pane` before the emitter adds the pane's ID; at least one field. */
export interface SplitPaneCommand {
  size?: number;
  collapsed?: boolean;
}

/**
 * Shared between a SplitView.Pane, the emitter and the renderer; never serialized.
 * `collapsed` is the last state native reported or JS commanded, whichever is later.
 */
export interface SplitPaneHandle {
  /** The pane's `id`, unique among its siblings; updated at commit. */
  id: string;
  collapsed: boolean;
  /** Installed by the emitter at create: merges into this batch's one request. */
  binding: { queue(command: SplitPaneCommand): void } | null;
}

/**
 * Names the host element a popover is anchored to. The emitter records the latest
 * created host element carrying it and resolves a popover's anchor to that element's
 * ID at flush, whatever order React created them in. A destroyed element keeps its
 * ID, so a menu whose anchor unmounted still names it and native reports it lost.
 */
export interface AnchorToken {
  target: ElementNode | null;
}

/** Internal: a fresh token that names no element until one carrying it is created. */
export const newAnchorToken = (): AnchorToken => ({ target: null });

/** Combobox links as JS components write them: each a node ID or a token. */
export interface HostCombobox {
  list?: Combobox["list"] | AnchorToken;
  button?: Combobox["button"] | AnchorToken;
}

/** A layer declaration as JS components write it: a popover may name its anchor by token. */
export type HostLayer =
  | Exclude<Layer, { popover: PopoverLayer }>
  | {
      popover: Omit<PopoverLayer, "anchor"> & {
        anchor: PopoverLayer["anchor"] | AnchorToken;
      };
    };

/** Host props share a wire-compatible style input; component validation enforces kind. */
export interface HostProps
  extends FocusProps<ViewStyle | TextStyle, PressFocusable>,
    LayoutProps,
    HostAccessibilityProps {
  onFileDrop?: (event: FileDropEvent) => void;
  windowDrag?: true;
  /** View: `ViewProps.focusRing`. */
  focusRing?: boolean;
  dropStyle?: StyleInput<ViewStyle>;
  /** Internal committed wrapper position; never serialized. */
  reorderIndex?: number;
  /** Internal committed row index checked against `row_action`; never serialized. */
  rowIndex?: number;
  /** View and Text: applied natively inside an emphasized selected list row. */
  selectedStyle?: StyleInput<ViewStyle | TextStyle>;
  /** Set by a selectable List: receives every native `selection_change`. */
  onListSelectionChange?: (
    event: import("./protocol.js").SelectionChange,
  ) => void;
  /** Set by a selectable List: this commit's owed `set_list_selection`. */
  listSelectionRequest?: ListSelectionRequest;
  /** Set by a List with onRowAction, after the renderer validated the row. */
  onListRowAction?: (index: number) => void;
  /** Set by OutlineList on its list View: receives every native `disclosure`. */
  onListDisclosure?: (event: import("./protocol.js").Disclosure) => void;
  /** Set by OutlineList on each row wrapper View: the `outline_row` declaration. */
  outlineRow?: import("./protocol.js").OutlineRow;
  /** View only: the `table` container declaration (v39). */
  table?: import("./protocol.js").Table;
  /** View only: the `table_cell` declaration of a body cell (v39). */
  tableCell?: import("./protocol.js").TableCell;
  /** View only: the native `chevron` mark (v50). */
  chevron?: import("./protocol.js").Chevron;
  /** View only: the `toolbar` overflow role (v58). */
  toolbar?: import("./protocol.js").Toolbar;
  /** Set by ToolbarItem (View only): what its row in the bar's » menu shows and does. */
  toolbarItemHandle?: import("./toolbar.js").ToolbarItemHandle;
  /**
   * Set by Toolbar on its » (View only): receives, on a native `toolbar_overflow`, the
   * handles of the listed items that are still this node's siblings, in child order.
   * Its presence also declares press interest, as `onPress` does.
   */
  onToolbarOverflow?: (
    items: readonly import("./toolbar.js").ToolbarItemHandle[],
  ) => void;
  /** Called only after the renderer validates the committed wrapper identity. */
  onReorder?: (event: {
    from: number;
    to: number;
    input: "pointer" | "keyboard";
  }) => void;
  /** Read once, at create: the batch that creates the element also asks for its focus. */
  autoFocus?: boolean;
  focusGroup?: import("./protocol.js").FocusGroup;
  /** View only: the `focus_entry` position of a focus group's entry cell (v52). */
  focusEntry?: number;
  /** Set by SplitView on its container View: the canonical `split` declaration. */
  split?: import("./protocol.js").Split;
  /**
   * Set by SplitView: receives each native `split_change` with its panes keyed by
   * `id`, including while the View or an ancestor is hidden.
   */
  onSplitChange?: (
    panes: Record<string, SplitPaneState>,
    info: { active: boolean },
  ) => void;
  /** Set by SplitView.Pane: the canonical `split_pane` declaration. */
  splitPane?: import("./protocol.js").SplitPane;
  /** Set by SplitView.Pane: identity, observed state and request bridge. */
  splitPaneHandle?: SplitPaneHandle;
  /** Set by SplitView.Pane: called when native reports a changed collapsed state. */
  onSplitPaneCollapsedChange?: (collapsed: boolean) => void;
  slider?: import("./protocol.js").SliderNodeProps;
  /** Set by Stepper: the complete wire declaration, `value` only when controlled. */
  stepper?: import("./protocol.js").StepperNodeProps;
  onValueChange?: (value: number) => void;
  onSlidingStart?: (value: number) => void;
  onSlidingComplete?: (value: number) => void;
  animating?: boolean;
  source?: import("./protocol.js").ImageSource;
  resizeMode?: import("./protocol.js").ResizeMode;
  onLoadStart?: () => void;
  onLoad?: (event: import("./protocol.js").ImageLoadEvent) => void;
  onError?: (event: import("./protocol.js").ImageErrorEvent) => void;
  children?: ReactNode;
  style?: StyleInput<ViewStyle | TextStyle>;
  /** Applied natively over `style` while hovered; JS is never told. */
  hoverStyle?: StyleInput<ViewStyle | TextStyle>;
  /** Applied natively over `style` and `hoverStyle` while pressed; JS is never told. */
  pressedStyle?: StyleInput<ViewStyle | TextStyle>;
  /** View, Text, TextInput and Image: applied natively while the window is not key (v53). */
  inactiveStyle?: StyleInput<ViewStyle | TextStyle>;
  /** Declares paragraph selection; nested Text stores it without effect. */
  selectable?: boolean;
  /** Maximum visible paragraph rows, 1 through 65535; inert on nested Text. */
  numberOfLines?: number;
  /** Native truncation; head/middle use tail for multiple rows or selectable Text. */
  ellipsizeMode?: "tail" | "middle" | "head" | "clip";
  hidden?: boolean;
  onPress?: () => void;
  /** View and Text only: sets the retained `context_menu` interest while present. */
  onContextMenu?: (event: ContextMenuRequestEvent) => void;
  /** Set by Menu (and package components) on the host element a popover anchors to. */
  anchor?: AnchorToken;
  /** Set by ScrollView on its viewport View; a Text with it is rejected. */
  scroll?: Scroll;
  /** View only: asks native to keep a View that scrolls one axis at its end. */
  stickToEnd?: boolean;
  /** Set by Button on its View: the wire's `default_action`. Other kinds ignore it. */
  defaultAction?: boolean;
  /** View only: called when a View that scrolls one axis leaves or reaches its end. */
  onAtEndChange?: (atEnd: boolean) => void;
  /** Set by ScrollView: makes what its ref holds, in place of a `ViewHandle`. */
  createHandle?: (request: RequestScroll) => ScrollViewHandle;
  list?: ListConfig;
  rows?: ListRows;
  /** Internal commit-only native scroll bridge, never serialized. */
  scrollMailbox?: ListScrollMailbox | undefined;
  /**
   * Set by a windowed List. The renderer calls it for each native `list_range` at
   * continuous priority, including while the View or an ancestor is hidden.
   */
  onListRange?: (request: ListRangeRequest) => void;
  /**
   * Set only by Modal and Menu on their internal `Layer` and `Popover` host elements,
   * which must be direct children of a root; any other host element carrying it is
   * rejected.
   */
  layer?: HostLayer;
  /** Set by Modal and Menu on their layer: called on a native `request_close`. */
  onRequestClose?: () => void;
  /** Set by Modal on its layer: called on a native `show`. */
  onShow?: () => void;
  /**
   * Set by Modal on its layer: called on a native `dismiss`, even while the layer is
   * hidden. It removes a closing layer, and Modal's own `onDismiss` runs after that
   * removal commits; a modal that is visible again keeps its layer.
   */
  onDismiss?: () => void;
  defaultValue?: string;
  /** Controlled text; its presence on mount fixes the input's mode. */
  value?: string;
  /**
   * Set by TextInput, Slider and Stepper: re-renders the control so a commit can carry its
   * conditional request even when no application state changed.
   */
  reconcileInput?: () => void;
  placeholder?: string;
  /**
   * Set by TextInput: the complete wire config of a multiline input, absent for a
   * single-line one. Presence is fixed for the node's lifetime.
   */
  multiline?: Multiline;
  /**
   * Native links of a single-line combobox input. ComboBox names its list and button
   * by token; the emitter resolves tokens to the elements' IDs at flush, omitting a
   * token that names no created element, and patches when a resolved ID changes.
   */
  combobox?: HostCombobox;
  /**
   * Set by ComboBox on a controlled input: the selection its owed request carries in
   * place of the mapped caret. A differing native selection also owes a request, so
   * the owner drops it at the next user edit, or it would undo caret moves.
   */
  inputSelection?: TextSelection;
  editable?: boolean;
  /**
   * Hides the input's text natively (PWD-1). TextInput sets it from `secureTextEntry`;
   * the emitter reads it by truth.
   */
  secure?: boolean;
  maxLength?: number;
  onChangeText?: (
    text: string,
    metadata: Omit<ChangeTextEvent, "text" | "sync">,
  ) => void;
  onSubmit?: () => void;
}

import { MAX_IMAGE_DATA_BYTES, MAX_IMAGE_PATH_BYTES } from "./protocol.js";
import { displayNone, normalizeOverlay, normalizeStyle } from "./style.js";

/**
 * Whether an element's declaration hides it: the `hidden` prop or `display: "none"` in
 * `style`, its normalized base style.
 */
export function declaredHidden(props: HostProps, style: Style): boolean {
  return Boolean(props.hidden) || displayNone(style);
}

interface Children {
  first: ChildNode | null;
  last: ChildNode | null;
}
interface ChildLinks {
  id: number | null;
  parent: ParentNode | null;
  previous: ChildNode | null;
  next: ChildNode | null;
  attached: boolean;
  hidden: boolean;
}
export interface RootNode extends Children {
  type: "Root";
  /**
   * A native root's ID, or null for a `<Window>` root that no commit has named yet:
   * it gets its ID from `identify` at the commit that first names it, so a render that
   * never commits takes none.
   */
  id: number | null;
  identify?: () => number;
}
/**
 * Normalized overlays of an element, kept to diff against the next props. One that sets
 * nothing is absent: most elements declare none, and six fields that only share an
 * empty style still took a quarter of every element's heap.
 */
interface Overlays {
  dropStyle?: Style | undefined;
  hoverStyle?: Style | undefined;
  focusStyle?: Style | undefined;
  pressedStyle?: Style | undefined;
  selectedStyle?: Style | undefined;
  inactiveStyle?: Style | undefined;
}
/** Normalized wire styles of an element, kept to diff against the next props. */
interface Styles extends Overlays {
  style: Style;
}
/** Canonical wire accessibility declaration, kept to diff against the next props. */
interface Semantics {
  accessibility: Accessibility | undefined;
}
export interface ViewNode extends ChildLinks, Children, Styles, Semantics {
  type: "View";
  props: HostProps;
}
export interface TextNode extends ChildLinks, Children, Styles, Semantics {
  type: "Text";
  props: HostProps;
}
export interface RawNode extends ChildLinks {
  type: "Raw";
  text: string;
}
/** The latest native edit state a snapshot reported for an input. */
export interface NativeInput {
  text: string;
  revision: number;
  /** In UTF-16 units of `text`, as the snapshot reported it. */
  selection: TextSelection;
  composing: boolean;
}
/** The state native creates an input with: the text, a caret at its end, revision zero. */
export function initialNative(text: string): NativeInput {
  return {
    text,
    revision: 0,
    selection: { anchor: text.length, head: text.length },
    composing: false,
  };
}
export interface TextInputNode extends ChildLinks, Children, Styles, Semantics {
  type: "TextInput";
  props: HostProps;
  /** Created with `value`; fixed for the node's lifetime. */
  controlled: boolean;
  /** Native text and revision as JS last observed them, never predicted. */
  native: NativeInput;
  /**
   * The revision of the last `set_input_state` sent, or null. Every request that
   * changes state is answered by a snapshot with a later revision, so no second
   * request is sent against the same revision while the first is in flight.
   */
  requested: number | null;
  /** Whether the value/defaultValue mode-switch warning was shown for this input. */
  modeWarned: boolean;
  /**
   * The last `value` and its normalization (`fieldText`), so a commit that keeps the
   * same value does not normalize it again.
   */
  normalizedValue: { raw: string; text: string } | null;
}
export interface ImageNode extends ChildLinks, Children, Styles, Semantics {
  type: "Image";
  props: HostProps;
  request: number;
  source: import("./protocol.js").ImageSource;
}
/** Native indicator host state; no animation frames cross into JS. */
export interface ActivityIndicatorNode
  extends ChildLinks,
    Children,
    Styles,
    Semantics {
  type: "ActivityIndicator";
  props: HostProps;
}
/** Latest native slider snapshot; retained independently of callback subscriptions. */
export interface SliderNode extends ChildLinks, Children, Styles, Semantics {
  type: "Slider";
  props: HostProps;
  native: { value: number; revision: number };
  /** Mode fixed at creation, and the last requested reported revision. */
  controlled: boolean;
  requested: number | null;
  modeWarned: boolean;
  conflictWarned: boolean;
}

/** Latest native stepper snapshot; retained independently of callback subscriptions. */
export interface StepperNode extends ChildLinks, Children, Styles, Semantics {
  type: "Stepper";
  props: HostProps;
  native: { value: number; revision: number };
  /** Mode fixed at creation, and the last requested reported revision. */
  controlled: boolean;
  requested: number | null;
  modeWarned: boolean;
  conflictWarned: boolean;
}

/**
 * Clamps exactly as native StepperProps.clamp for validated declarations: never
 * wraps or snaps, and stores negative zero as positive zero (`+ 0`).
 */
export function clampStepper(
  props: import("./protocol.js").StepperNodeProps,
  requested: number,
): number {
  return Math.min(props.max ?? 59, Math.max(props.min ?? 0, requested)) + 0;
}

/** Clamps and snaps exactly as native SliderProps.snap for validated declarations. */
export function snapSlider(
  props: import("./protocol.js").SliderNodeProps,
  requested: number,
): number {
  const minimum = props.min ?? 0;
  const maximum = props.max ?? 1;
  const step = props.step ?? 0;
  const clamp = (value: number) => Math.min(maximum, Math.max(minimum, value));
  let value = clamp(requested);
  const quotient = (value - minimum) / step;
  if (step > 0 && minimum < maximum && Number.isFinite(quotient)) {
    const maximumCount = (maximum - minimum) / step;
    const rounded = Math.round(maximumCount);
    const lastStep =
      Math.abs(maximumCount - rounded) <=
      Math.abs(maximumCount) * Number.EPSILON
        ? rounded
        : Math.floor(maximumCount);
    value = clamp(minimum + Math.min(Math.round(quotient), lastStep) * step);
  }
  return value;
}

export type ElementNode =
  | SliderNode
  | StepperNode
  | ViewNode
  | TextNode
  | TextInputNode
  | ImageNode
  | ActivityIndicatorNode;
export type ChildNode = ElementNode | RawNode;
export type ParentNode = RootNode | ElementNode;
export type Node = RootNode | ChildNode;
export function makeElement(
  type:
    | "View"
    | "Text"
    | "TextInput"
    | "Image"
    | "ActivityIndicator"
    | "Slider"
    | "Stepper",
  props: HostProps,
): ElementNode {
  const fields = {
    props,
    style: normalizeStyle(props.style, type),
    ...declaredOverlays(props, type),
    accessibility: accessibilityDeclaration(props),
    id: null,
    parent: null,
    previous: null,
    next: null,
    first: null,
    last: null,
    attached: false,
    hidden: false,
  };
  if (type === "Slider")
    return {
      ...fields,
      type,
      native: {
        value: snapSlider(
          props.slider ?? {},
          props.slider?.value ??
            props.slider?.default_value ??
            props.slider?.min ??
            0,
        ),
        revision: 0,
      },
      controlled: props.slider?.value !== undefined,
      requested: null,
      modeWarned: false,
      conflictWarned: false,
    };
  if (type === "Stepper")
    return {
      ...fields,
      type,
      native: {
        value: clampStepper(
          props.stepper ?? {},
          props.stepper?.value ??
            props.stepper?.default_value ??
            props.stepper?.min ??
            0,
        ),
        revision: 0,
      },
      controlled: props.stepper?.value !== undefined,
      requested: null,
      modeWarned: false,
      conflictWarned: false,
    };
  if (type === "Image") {
    const source = validateImageProps(props, fields);
    return { ...fields, type, request: 1, source };
  }
  if (type === "TextInput")
    return {
      ...fields,
      type,
      controlled: props.value !== undefined,
      native: initialNative(props.value ?? ""),
      requested: null,
      modeWarned: false,
      normalizedValue: null,
    };
  return { ...fields, type };
}

/** Every overlay, in the order their errors win. */
const OVERLAYS = [
  "dropStyle",
  "hoverStyle",
  "focusStyle",
  "pressedStyle",
  "selectedStyle",
  "inactiveStyle",
] as const;

/** The kinds native takes an overlay on, for the two it refuses elsewhere. */
const OVERLAY_KINDS: { readonly [Prop in keyof Overlays]?: string[] } = {
  selectedStyle: ["View", "Text"],
  inactiveStyle: ["View", "Text", "TextInput", "Image"],
};

/** The normalized overlay `prop` of `props`, or undefined when it sets nothing. */
export function overlayOf(
  props: HostProps,
  type: string,
  prop: keyof Overlays,
): Style | undefined {
  const declared = props[prop];
  if (declared == null) return undefined;
  if (OVERLAY_KINDS[prop]?.includes(type) === false)
    throw new TypeError(`${type} does not support ${prop}`);
  const overlay = normalizeOverlay(props.style, declared, type, prop);
  return Object.keys(overlay).length ? overlay : undefined;
}

/** The overlays `props` declares that set something. */
function declaredOverlays(props: HostProps, type: string): Overlays {
  const overlays: Overlays = {};
  for (const prop of OVERLAYS) {
    const overlay = overlayOf(props, type, prop);
    if (overlay) overlays[prop] = overlay;
  }
  return overlays;
}

export function makeRaw(text: string): RawNode {
  return {
    type: "Raw",
    text,
    id: null,
    parent: null,
    previous: null,
    next: null,
    attached: false,
    hidden: false,
  };
}
export function nativeId(instance: Node): number {
  if (instance.id !== null) return instance.id;
  if (instance.type === "Root" && instance.identify) {
    instance.id = instance.identify();
    return instance.id;
  }
  throw new Error("Dekto internal invariant: native node has no identity");
}
export function unlink(child: ChildNode): void {
  const parent = child.parent;
  if (!parent) return;
  if (child.previous) child.previous.next = child.next;
  else parent.first = child.next;
  if (child.next) child.next.previous = child.previous;
  else parent.last = child.previous;
  child.parent = child.previous = child.next = null;
}
export function link(
  parent: ParentNode,
  child: ChildNode,
  before: ChildNode | null = null,
): void {
  unlink(child);
  child.parent = parent;
  child.next = before;
  child.previous = before ? before.previous : parent.last;
  if (child.previous) child.previous.next = child;
  else parent.first = child;
  if (before) before.previous = child;
  else parent.last = child;
}

/** Runtime validation also protects callers using raw host strings or untyped JS. */
export function validateImageProps(
  props: HostProps,
  styles: Styles,
): import("./protocol.js").ImageSource {
  if (props.children !== undefined && props.children !== null)
    throw new TypeError("Image cannot contain children");
  if (props.scroll !== undefined || props.list !== undefined)
    throw new TypeError("Image cannot scroll or virtualize children");
  if (
    [
      styles.style,
      styles.hoverStyle,
      styles.focusStyle,
      styles.pressedStyle,
      styles.inactiveStyle,
    ].some((style) => style?.padding !== undefined)
  )
    throw new TypeError("Image cannot have padding; use a View wrapper");
  if (
    props.resizeMode !== undefined &&
    !["contain", "cover", "stretch", "center"].includes(props.resizeMode)
  )
    throw new TypeError("Invalid Image resizeMode");
  const source = props.source;
  if (
    !source ||
    typeof source !== "object" ||
    Reflect.ownKeys(source).length !== 1
  )
    throw new TypeError("Image source must have exactly one key");
  const key = Object.keys(source)[0];
  if (key === "dropped") {
    if (
      !Number.isInteger(source.dropped) ||
      (source.dropped ?? 0) < 1 ||
      (source.dropped ?? 0) > 0xffffffff
    )
      throw new TypeError("Dropped Image handle must be a nonzero u32");
    return { dropped: source.dropped as number };
  }
  if (key !== "bundle" && key !== "file" && key !== "data")
    throw new TypeError("Invalid Image source key");
  const value = source[key];
  if (typeof value !== "string")
    throw new TypeError("Image source must be a string");
  const limit = key === "data" ? MAX_IMAGE_DATA_BYTES : MAX_IMAGE_PATH_BYTES;
  if (value.length > limit)
    throw new TypeError("Image source exceeds byte limit");
  let bytes = 0;
  for (let index = 0; index < value.length; index++) {
    const unit = value.charCodeAt(index);
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const low = value.charCodeAt(++index);
      if (!(low >= 0xdc00 && low <= 0xdfff))
        throw new TypeError("Invalid Image source Unicode");
      bytes += 4;
    } else if (unit >= 0xdc00 && unit <= 0xdfff)
      throw new TypeError("Invalid Image source Unicode");
    else bytes += unit < 0x80 ? 1 : unit < 0x800 ? 2 : 3;
    if (bytes > limit) throw new TypeError("Image source exceeds byte limit");
  }
  return key === "bundle"
    ? { bundle: value }
    : key === "file"
      ? { file: value }
      : { data: value };
}

/** Owned wire intent; never contains React state or callbacks. */
export type ListScrollRequest =
  | { index: number; view_position: number; view_offset: number }
  | { offset: number }
  | { end: true };

/** A movement of a View that scrolls one axis; `animated` is absent rather than false. */
export type ViewScrollRequest = ({ offset: number } | { end: true }) & {
  animated?: true;
};

/**
 * Queues what `read` returns for the element's committed `scroll` and brings about the
 * commit that carries it, in place of the element's earlier request. Does nothing when
 * `read` returns nothing, and does not call it once the element is gone.
 */
export type RequestScroll = (
  read: (scroll: Scroll | undefined) => ViewScrollRequest | undefined,
) => void;

/** Commit-only bridge between a list sentinel and its current native instance. */
export interface ListScrollMailbox {
  binding: { queue(command: ListScrollRequest): void } | null;
  command: ListScrollRequest | null;
  dispatch: (() => void) | null;
}
