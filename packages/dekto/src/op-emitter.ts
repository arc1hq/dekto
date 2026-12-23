import {
  accessibilityDeclaration,
  accessibilityEqual,
} from "./accessibility.js";
import type { ScrollViewHandle } from "./components.js";
import {
  bindSplitPane,
  emitRows,
  emitSelections,
  emitSplitPanes,
} from "./emitter-queues.js";
import type { PressFocusable, ViewHandle } from "./focus-props.js";
import type { Host } from "./host.js";
import {
  type CanonicalFocusGroup,
  chevronKey,
  equalLayer,
  focusEntryOf,
  inputProps,
  isObject,
  multilineEqual,
  normalizeFocusGroup,
  sameOutlineRow,
  sameRowMetadata,
  sameSelectionConfig,
  sameSplit,
  sameSplitPane,
  sameTable,
  sameTableCell,
  toolbarKey,
  validateDragDropAndContextMenu,
  validateIndicator,
  validateInputText,
  validateLayer,
  validateRole,
  validateStepper,
  validateStructure,
  validateTextLines,
} from "./host-validate.js";
import {
  type Combobox,
  type Kind,
  type Layer,
  type Op,
  PROTOCOL_VERSION,
  type Props,
  type PropsPatch,
  type SetInputStateOp,
  type TextInputNodeProps,
  type TextNodeProps,
  type TextSelection,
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
  ViewScrollRequest,
} from "./shadow-tree.js";
import {
  type ChildNode,
  clampStepper,
  declaredHidden,
  type ElementNode,
  initialNative,
  link,
  nativeId,
  overlayOf,
  type ParentNode,
  type RawNode,
  type SliderNode,
  type StepperNode,
  snapSlider,
  type TextInputNode,
  unlink,
  validateImageProps,
} from "./shadow-tree.js";
import { framed, normalizeStyle } from "./style.js";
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

function columnsOf(group: CanonicalFocusGroup | undefined): number | undefined {
  return group?.orientation === "both" ? group.columns : undefined;
}

/** The `focusable` native holds for `props`; null is absence, which each kind defaults. */
function focusableOf(
  type: ElementNode["type"],
  props: HostProps,
): PressFocusable {
  const focusable =
    props.focusable ??
    (type === "TextInput" || type === "Slider" || type === "Stepper");
  return focusable === "keyboard" ? focusable : Boolean(focusable);
}

/** The elements `warnUnfocusable` has named. */
const warnedUnfocusable = /* @__PURE__ */ new WeakSet<ChildNode>();

/**
 * Development only: says once per element that a focus request cannot reach it, because its
 * own committed props keep it from taking focus. What else native refuses (a hidden element,
 * one behind a modal) can change at any moment, so it is no mistake of the app.
 */
function warnUnfocusable(target: ChildNode): void {
  if (
    target.type === "Raw" ||
    focusableOf(target.type, target.props) ||
    warnedUnfocusable.has(target)
  )
    return;
  warnedUnfocusable.add(target);
  console.warn(
    `${target.type}: focus() and autoFocus do nothing on an element that is disabled or not focusable`,
  );
}

/**
 * Development only: native lays a nested Text out as part of its paragraph, so it has no
 * frame to report.
 */
function warnInlineLayout(instance: ElementNode): void {
  if (instance.parent?.type === "Text")
    console.warn(
      "Text: onLayout is never called on a Text inside a Text; put it on the outer one",
    );
}

/** Native press interest: `onPress`, or a toolbar's » activation (`toolbar_overflow`). */
function pressable(props: HostProps): boolean {
  return Boolean(props.onPress || props.onToolbarOverflow);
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

export function createEmitter(
  host: Host,
  /** `reported`: native reports the failure itself, so the renderer only stops. */
  fatal: (error: unknown, reported: boolean) => void,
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
  const pendingScrolls = new Map<
    ElementNode,
    ListScrollRequest | ViewScrollRequest
  >();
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
  // The focus requests the next batch carries, in call order. A request replaces an equal
  // earlier one of the same element, which changes no outcome: native folds them in order.
  const pendingFocuses = new Map<string, Extract<Op, { op: "focus" }>>();
  // Weak, so neither costs a removal anything. A handle holds its element's ID and not the
  // element, so one the app keeps after unmount keeps no removed element alive.
  const focused = new WeakSet<ChildNode>();
  const handles = new WeakMap<ElementNode, ViewHandle | ScrollViewHandle>();
  // What makes React commit in the caller's lane: one dispatch per mounted root, since the
  // element's own need not be known. The first commit carries the requests of all.
  const committers = new Set<() => void>();
  function requestCommit(): void {
    for (const commit of committers) commit();
  }
  function queueFocus(id: number, focused: boolean): void {
    const key = `${id}${focused}`;
    pendingFocuses.delete(key);
    pendingFocuses.set(key, { op: "focus", id, focused });
  }
  function requestFocus(id: number, focused: boolean): void {
    if (!live.has(id)) return;
    queueFocus(id, focused);
    requestCommit();
  }
  /** What a ref on `instance` holds: one object for the instance's whole life. */
  function handleOf(instance: ElementNode): ViewHandle | ScrollViewHandle {
    let handle = handles.get(instance);
    if (!handle) {
      const id = nativeId(instance);
      handle = instance.props.createHandle?.((read) => {
        const target = live.get(id);
        if (!target || target.type === "Raw") return;
        const request = read(target.props.scroll);
        if (!request) return;
        pendingScrolls.set(target, request);
        requestCommit();
      }) ?? {
        focus: () => requestFocus(id, true),
        blur: () => requestFocus(id, false),
        isFocused() {
          const target = live.get(id);
          return target !== undefined && focused.has(target);
        },
      };
      handles.set(instance, handle);
    }
    return handle;
  }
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
        if (current.hoverStyle) props.hover_style = current.hoverStyle;
        if (current.focusStyle) props.focus_style = current.focusStyle;
        if (current.pressedStyle) props.pressed_style = current.pressedStyle;
        if (current.selectedStyle) props.selected_style = current.selectedStyle;
        if (current.inactiveStyle) props.inactive_style = current.inactiveStyle;
        if (current.props.focusable)
          props.focusable = focusableOf(current.type, current.props);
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
          // By truth, like the handlers: a mistyped value hides the text.
          if (current.props.secure) props.secure = true;
          if (current.props.maxLength !== undefined)
            props.max_length_utf16 = current.props.maxLength;
          if (framed(current.style)) props.frame = true;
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
        if (current.props.onLayout) {
          props.layout_change = true;
          if (process.env.NODE_ENV !== "production") warnInlineLayout(current);
        }
        if (current.props.stickToEnd) props.stick_to_end = true;
        if (current.props.onAtEndChange) props.at_end_change = true;
        if (current.type === "View") {
          if (current.props.windowDrag) props.window_drag = true;
          if (current.props.focusRing) props.focus_ring = true;
          if (current.props.defaultAction) props.default_action = true;
          if (current.props.onFileDrop) props.drop = { files: true };
          if (current.dropStyle) props.drop_style = current.dropStyle;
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
      if (current.type === "View") bindSplitPane(current, pendingSplitPanes);
      if (current.type === "View" && current.props.scrollMailbox) {
        current.props.scrollMailbox.binding = {
          queue: (command) => pendingScrolls.set(current, command),
        };
      }
      // An explicit stack keeps deep declarative trees off the interpreter stack.
      if (current.type === "Raw") continue;
      if (current.props.autoFocus) queueFocus(nativeId(current), true);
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
    const focusEntry = focusEntryOf(instance.type, props.focusEntry);
    validateDragDropAndContextMenu(instance.type, props);
    validateStructure(instance.type, props);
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
    // An unchanged declaration normalizes as it did, so it is checked once.
    const oldFocusGroup =
      props.focusGroup === instance.props.focusGroup
        ? focusGroup
        : normalizeFocusGroup(instance.type, instance.props.focusGroup);
    const focusGroupChanged =
      focusGroup?.orientation !== oldFocusGroup?.orientation ||
      focusGroup?.wrap !== oldFocusGroup?.wrap ||
      focusGroup?.activation !== oldFocusGroup?.activation ||
      columnsOf(focusGroup) !== columnsOf(oldFocusGroup);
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
        ? overlayOf(props, instance.type, "dropStyle")
        : instance.dropStyle;
    const dropStyleChanged = !stylesEqual(dropStyle, instance.dropStyle);
    const windowDragChanged = instance.props.windowDrag !== props.windowDrag;
    const focusRingChanged = !instance.props.focusRing !== !props.focusRing;
    const dropChanged =
      Boolean(props.onFileDrop) !== Boolean(instance.props.onFileDrop);
    const hoverStyle =
      baseChanged || instance.props.hoverStyle !== props.hoverStyle
        ? overlayOf(props, instance.type, "hoverStyle")
        : instance.hoverStyle;
    const focusStyle =
      baseChanged || instance.props.focusStyle !== props.focusStyle
        ? overlayOf(props, instance.type, "focusStyle")
        : instance.focusStyle;
    const pressedStyle =
      baseChanged || instance.props.pressedStyle !== props.pressedStyle
        ? overlayOf(props, instance.type, "pressedStyle")
        : instance.pressedStyle;
    const selectedStyle =
      baseChanged || instance.props.selectedStyle !== props.selectedStyle
        ? overlayOf(props, instance.type, "selectedStyle")
        : instance.selectedStyle;
    const selectedChanged = !stylesEqual(selectedStyle, instance.selectedStyle);
    const inactiveStyle =
      baseChanged || instance.props.inactiveStyle !== props.inactiveStyle
        ? overlayOf(props, instance.type, "inactiveStyle")
        : instance.inactiveStyle;
    const inactiveChanged = !stylesEqual(inactiveStyle, instance.inactiveStyle);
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
        list?.stick_to_end !== previousList?.stick_to_end ||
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
    const observes = Boolean(props.onLayout);
    if (observes !== Boolean(instance.props.onLayout)) {
      inputPatch.layout_change = { set: observes };
      if (process.env.NODE_ENV !== "production" && observes)
        warnInlineLayout(instance);
    }
    if (Boolean(props.stickToEnd) !== Boolean(instance.props.stickToEnd))
      inputPatch.stick_to_end = { set: Boolean(props.stickToEnd) };
    if (Boolean(props.onAtEndChange) !== Boolean(instance.props.onAtEndChange))
      inputPatch.at_end_change = { set: Boolean(props.onAtEndChange) };
    if (
      instance.type === "View" &&
      Boolean(props.defaultAction) !== Boolean(instance.props.defaultAction)
    )
      inputPatch.default_action = { set: Boolean(props.defaultAction) };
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
      if (Boolean(props.secure) !== Boolean(instance.props.secure))
        inputPatch.secure = { set: Boolean(props.secure) };
      if (framed(style) !== framed(instance.style))
        inputPatch.frame = { set: !framed(instance.style) };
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
      bindSplitPane(instance, pendingSplitPanes);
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
    // Only a change is written, so an element keeps no field for an overlay it never had.
    if (dropStyleChanged) instance.dropStyle = dropStyle;
    if (hoverChanged) instance.hoverStyle = hoverStyle;
    if (focusChanged) instance.focusStyle = focusStyle;
    if (pressedChanged) instance.pressedStyle = pressedStyle;
    if (selectedChanged) instance.selectedStyle = selectedStyle;
    if (inactiveChanged) instance.inactiveStyle = inactiveStyle;
    instance.accessibility = accessibility;
    if (
      instance.id !== null &&
      (windowDragChanged ||
        focusRingChanged ||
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
      if (focusRingChanged)
        patch.focus_ring = props.focusRing ? { set: true } : "reset";
      if (dropChanged)
        patch.drop = props.onFileDrop ? { set: { files: true } } : "reset";
      if (dropStyleChanged)
        patch.drop_style = dropStyle ? { set: dropStyle } : "reset";
      if (focusGroupChanged)
        patch.focus_group = focusGroup ? { set: focusGroup } : "reset";
      if (focusEntryChanged)
        patch.focus_entry =
          focusEntry === undefined ? "reset" : { set: focusEntry };
      if (styleChanged)
        patch.style = Object.keys(style).length ? { set: style } : "reset";
      if (hoverChanged)
        patch.hover_style = hoverStyle ? { set: hoverStyle } : "reset";
      if (focusChanged)
        patch.focus_style = focusStyle ? { set: focusStyle } : "reset";
      if (focusableChanged)
        patch.focusable = { set: focusableOf(instance.type, props) };
      if (pressedChanged)
        patch.pressed_style = pressedStyle ? { set: pressedStyle } : "reset";
      if (selectedChanged)
        patch.selected_style = selectedStyle ? { set: selectedStyle } : "reset";
      if (inactiveChanged)
        patch.inactive_style = inactiveStyle ? { set: inactiveStyle } : "reset";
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
    emitRows(ops, pendingLists, committedRows);
    emitSelections(ops, pendingSelections);
    emitSplitPanes(ops, pendingSplitPanes, live);
    for (const [instance, command] of pendingScrolls) {
      if (instance.id !== null && live.has(instance.id) && instance.attached)
        ops.push({ op: "scroll_list", id: nativeId(instance), ...command });
    }
    pendingScrolls.clear();
    for (const request of pendingFocuses.values()) {
      const target = live.get(request.id);
      // Removed since the call, by this commit or one before it.
      if (!target) continue;
      if (process.env.NODE_ENV !== "production" && request.focused)
        warnUnfocusable(target);
      ops.push(request);
    }
    pendingFocuses.clear();
    const batch = api.enclose ? api.enclose(ops) : ops;
    ops = [];
    if (!isStopped() && batch.length) {
      try {
        host.commit({ version: PROTOCOL_VERSION, ops: batch });
      } catch (error) {
        // The batch still goes to native, which stops the session as it refuses it. Over
        // the operation limit native's stop says how many the commit needed, so a line of
        // the renderer's own would only be a second report of the same failure.
        fatal(error, batch.length > MAX_OPS);
      }
    }
  }
  const api = {
    live,
    sliding,
    /** The elements native last reported as focused; events alone change it. */
    focused,
    committers,
    handleOf,
    place,
    remove,
    visibility,
    update,
    flush,
    /**
     * Set by `<Window>` when it is first used: makes the batch of a commit out of its
     * ops, so window opens can go first and closes last. Absent, the batch is the ops.
     */
    enclose: null as ((ops: Op[]) => Op[]) | null,
    updateText(instance: RawNode, value: string): void {
      // Before anything changes, so a boundary above catches a refusal: this commit's
      // other changes go out without this text, then the fallback's commit.
      const text = boundedText(value, "Text");
      // What native holds unless the node is hidden: a batch it refuses ends the session.
      // Both strings are well-formed, so where one begins with the other it is cut on a
      // code point, and the piece is well-formed too.
      const held = instance.text;
      instance.text = text;
      if (instance.id !== null && !instance.hidden) {
        const id = nativeId(instance);
        ops.push(
          held && text.startsWith(held)
            ? { op: "append_text", id, text: text.slice(held.length) }
            : { op: "text", id, text },
        );
      }
    },
  };
  return api;
}
