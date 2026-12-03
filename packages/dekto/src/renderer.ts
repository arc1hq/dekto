import { createElement, type ReactNode, useReducer } from "react";
import { jsx } from "react/jsx-runtime";
import Reconciler from "react-reconciler";
import { ConcurrentRoot, NoEventPriority } from "react-reconciler/constants.js";
import type { AccessibilityProps } from "./accessibility.js";
import {
  type ContextMenuRequestEvent,
  dispatchAtPriority,
  type FileDropEvent,
} from "./events.js";
import { fatalMessage } from "./fatal.js";
import type { FocusProps } from "./focus-props.js";
import type { Host } from "./host.js";
import { createHostConfig } from "./host-config.js";
import {
  createWindowDeclarations,
  WindowDeclarationsContext,
} from "./menu-bar.js";
import { type RootPortal, RootPortalContext } from "./modal.js";
import { createEmitter, owesInputRequest } from "./op-emitter.js";
import {
  type AccessibilityRole,
  type ChangeTextEvent,
  MAX_MULTILINE_LINES,
  MAX_TEXT_BYTES,
  type Multiline,
  PROTOCOL_VERSION,
} from "./protocol.js";
import {
  type ChildNode,
  declaredHidden,
  type Node,
  type RootNode,
  type SplitPaneState,
} from "./shadow-tree.js";
import {
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";
import type { ToolbarItemHandle } from "./toolbar.js";
import { boundedInput } from "./wire-text.js";

// Development props can contain React's non-enumerable key warning accessor,
// which JSX diagnoses as a key spread. Preserve createElement's development path.
type ForwardHostElement = (
  type: "View" | "Text" | "Image",
  props: ViewProps | TextProps | ImageProps,
) => ReactNode;

// React's runtime accepts custom renderer strings; its JSX types list DOM tags.
const hostElement: ForwardHostElement =
  process.env.NODE_ENV === "production"
    ? (jsx as (type: string, props: unknown) => ReactNode)
    : createElement;

/** Visibility of an interaction target, including retained hidden ancestors. */
function hiddenTarget(instance: ChildNode): boolean {
  for (
    let ancestor: Node | null = instance;
    ancestor && ancestor.type !== "Root";
    ancestor = ancestor.parent
  )
    if (
      ancestor.hidden ||
      (ancestor.type !== "Raw" &&
        declaredHidden(ancestor.props, ancestor.style))
    )
      return true;
  return false;
}

export interface ViewProps extends FocusProps<ViewStyle>, AccessibilityProps {
  /** Declares a native window drag region; omit to disable. */
  windowDrag?: true;
  /** Presence declares native file acceptance; receives the latest committed callback. */
  onFileDrop?: (event: FileDropEvent) => void;
  /** Native overlay on the resolved file target, after every other overlay. */
  dropStyle?: StyleInput<ViewStyle>;
  /** Declares native group navigation; defaults to both axes, wrapping, manual activation. */
  focusGroup?: import("./protocol.js").FocusGroup;
  /**
   * With `focusGroup`: the position, among this View's children, of the cell where
   * Tab and Shift+Tab enter the group, such as a calendar's day. Hidden children
   * count. When that cell has no focus stop, the group enters on its checked or
   * selected member, else its first (Shift+Tab: last) stop.
   */
  focusEntry?: number;
  children?: ReactNode;
  style?: StyleInput<ViewStyle>;
  /**
   * Applied over `style` while the pointer is over this View or a descendant, as CSS
   * `:hover`. Evaluated natively: hover never runs JS and keeps working while JS is
   * busy. Each wire field overrides `style`'s; padding, margin and `flex` are
   * completed from `style`, so `paddingTop` alone keeps the other edges.
   */
  hoverStyle?: StyleInput<ViewStyle>;
  /**
   * Applied over `style` and `hoverStyle` from a primary press-down on this View (it
   * needs `onPress`) or on a pressable descendant until release, as CSS `:active`.
   * Evaluated natively; JS still receives only one `onPress`, on release.
   */
  pressedStyle?: StyleInput<ViewStyle>;
  /**
   * Applied natively over `style` while this View is inside a selected row of a
   * selectable List that holds focus in the active window, as for white text on the
   * accent highlight. Edges are completed from `style`, as for `hoverStyle`.
   */
  selectedStyle?: StyleInput<ViewStyle>;
  /**
   * Applied natively over `style`, under the focus, hover and pressed overlays, while
   * this View's window is not key (another window or app is active), as AppKit dims
   * toolbar content. Evaluated natively, so it follows activation while JS is busy.
   * Edges are completed from `style`, as for `hoverStyle`.
   */
  inactiveStyle?: StyleInput<ViewStyle>;
  hidden?: boolean;
  onPress?: () => void;
  /**
   * Called on a secondary click, or a Control-click, on this View or a descendant
   * without its own handler, with the point in window logical points. That press
   * moves no focus and delivers no `onPress`. Render a `Menu` at the point to show a
   * context menu.
   */
  onContextMenu?: (event: ContextMenuRequestEvent) => void;
}
/** Uncontrolled single-line native input; later defaultValue changes are ignored. */
export interface ImageProps extends FocusProps<ViewStyle>, AccessibilityProps {
  source:
    | Exclude<import("./protocol.js").ImageSource, { dropped: number }>
    | { dropped: import("./events.js").DroppedFileHandle };
  resizeMode?: import("./protocol.js").ResizeMode;
  style?: StyleInput<ViewStyle>;
  hoverStyle?: StyleInput<ViewStyle>;
  pressedStyle?: StyleInput<ViewStyle>;
  /** As `ViewProps.inactiveStyle`. */
  inactiveStyle?: StyleInput<ViewStyle>;
  hidden?: boolean;
  onPress?: () => void;
  onLoadStart?: () => void;
  onLoad?: (event: import("./protocol.js").ImageLoadEvent) => void;
  onError?: (event: import("./protocol.js").ImageErrorEvent) => void;
}
/** Declares a replaced leaf. This protocol stage paints only its styled box. */
export function Image(props: ImageProps): ReactNode {
  return hostElement("Image", props);
}
/** Props shared by single-line and multiline inputs. */
interface TextInputCommonProps
  extends FocusProps<TextStyle>,
    Omit<AccessibilityProps, "accessibilityRole"> {
  /** As `AccessibilityProps.accessibilityRole`, and `"searchbox"` makes it a search field. */
  accessibilityRole?: AccessibilityRole;
  /**
   * Initial text of an uncontrolled input, never the live edit buffer. A multiline
   * input stores LF as its only line separator: CRLF becomes one LF, and CR, U+2028
   * and U+2029 each become LF, here and in `placeholder` and `value`. A single-line
   * input holds none of them: CRLF becomes one space, and CR, LF, U+2028 and U+2029
   * each become a space, as typing and paste do. Lone surrogates become U+FFFD. Text
   * over MAX_TEXT_BYTES UTF-8 bytes once normalized throws at render.
   */
  defaultValue?: string;
  /**
   * Makes the input controlled: native editing still echoes every keystroke at once,
   * and after each commit and each native change the field is brought back to `value`
   * whenever they differ and no composition is in progress, keeping the caret's
   * offset (clamped to the new text; a caret at the end stays at the end). To accept
   * typing, update `value` from `onChangeText`. Whether `value` is present is fixed on
   * mount; switch between controlled and uncontrolled by remounting (a new `key`).
   */
  value?: string;
  placeholder?: string;
  /** False makes the text read-only; a non-boolean throws a TypeError at render. */
  editable?: boolean;
  /**
   * Inclusive UTF-16 length limit on what is added, an integer from 0 to MAX_TEXT_BYTES
   * (1,048,576); anything else, `Infinity` included, throws at render. Like a
   * browser `maxlength`, it bounds only what the user types, pastes or composes: a
   * `value` or `defaultValue` the app sets may be longer and is shown unchanged, and
   * lowering the limit below the current text keeps that text. While the text is over
   * the limit, typing is refused and deleting allowed until the text fits.
   */
  maxLength?: number;
  style?: StyleInput<TextStyle>;
  hoverStyle?: StyleInput<TextStyle>;
  pressedStyle?: StyleInput<TextStyle>;
  /** As `ViewProps.inactiveStyle`. */
  inactiveStyle?: StyleInput<TextStyle>;
  hidden?: boolean;
  onChangeText?: (
    text: string,
    metadata: Omit<ChangeTextEvent, "text" | "sync">,
  ) => void;
  onSubmit?: () => void;
}
/** A single-line input: Enter submits and never inserts a newline. */
export interface SingleLineTextInputProps extends TextInputCommonProps {
  multiline?: false;
  numberOfLines?: never;
  maxNumberOfLines?: never;
  /** Enter always submits on a single-line input; `"submit"` is accepted for parity. */
  submitBehavior?: "submit";
}
/** A wrapping input whose text may hold LF line breaks. */
export interface MultilineTextInputProps extends TextInputCommonProps {
  /**
   * Selects a wrapping, multi-row input. The mode is fixed when the native input is
   * created: toggling it remounts the input, so an uncontrolled one restarts from
   * `defaultValue`, and selection and undo history are lost.
   */
  multiline: true;
  /**
   * Fixed visible row count, an integer from 1 to 10,000: the input is exactly this
   * many lines tall and scrolls when the text has more. It wins over
   * `maxNumberOfLines` when both are set.
   */
  numberOfLines?: number;
  /**
   * Grows with its text from one line up to this many, an integer from 1 to 10,000,
   * then scrolls. Without it, and without `numberOfLines`, the input grows unbounded.
   */
  maxNumberOfLines?: number;
  /**
   * What Enter does: `"newline"` (the default) inserts a line break, and Cmd+Enter
   * submits; `"submit"` posts `onSubmit`, and Shift+Enter or Option+Enter inserts a
   * line break. Both key conventions are native.
   */
  submitBehavior?: "newline" | "submit";
}
/**
 * TextInput props. The `multiline` discriminant keeps line counts and
 * `submitBehavior="newline"` off a single-line input.
 */
export type TextInputProps = SingleLineTextInputProps | MultilineTextInputProps;
function visibleLines(
  name: "numberOfLines" | "maxNumberOfLines",
  count: number | undefined,
): number | undefined {
  if (
    count !== undefined &&
    !(Number.isInteger(count) && count >= 1 && count <= MAX_MULTILINE_LINES)
  )
    throw new TypeError(
      `TextInput ${name} must be an integer from 1 to ${MAX_MULTILINE_LINES}`,
    );
  return count;
}
/**
 * The complete wire config of a multiline input. Validation runs during render, so
 * an invalid count throws before any batch is emitted; native would otherwise
 * reject the whole batch.
 */
function multilineConfig(props: MultilineTextInputProps): Multiline {
  const fixed = visibleLines("numberOfLines", props.numberOfLines);
  const maximum = visibleLines("maxNumberOfLines", props.maxNumberOfLines);
  const behavior = props.submitBehavior ?? "newline";
  if (behavior !== "newline" && behavior !== "submit")
    throw new TypeError(
      'TextInput submitBehavior must be "newline" or "submit"',
    );
  const bound = fixed ?? maximum;
  return {
    enter: behavior,
    min_lines: fixed ?? 1,
    ...(bound === undefined ? {} : { max_lines: bound }),
  };
}
/** A fresh state object, so every dispatch re-renders. */
const renew = (_: object) => ({});
/**
 * A focusable leaf edited natively, single-line unless `multiline`; see
 * `TextInputCommonProps.value`.
 */
export function TextInput(props: TextInputProps): ReactNode {
  // Lets a native snapshot start a commit for this input alone, so a controlled
  // value is reasserted even when the application's state did not change.
  const [, reconcileInput] = useReducer(renew, {});
  // Single-line inputs ignore the multiline-only props at runtime as well, so a
  // caller that bypasses the types cannot produce a wire error with them.
  const {
    multiline: _multiline,
    numberOfLines: _numberOfLines,
    maxNumberOfLines: _maxNumberOfLines,
    submitBehavior: _submitBehavior,
    ...common
  } = props;
  const limit = props.maxLength;
  if (
    limit !== undefined &&
    !(Number.isInteger(limit) && limit >= 0 && limit <= MAX_TEXT_BYTES)
  )
    throw new TypeError(
      `TextInput maxLength must be an integer from 0 to ${MAX_TEXT_BYTES}`,
    );
  const multiline = props.multiline === true;
  boundedInput("value", props.value, multiline);
  boundedInput("placeholder", props.placeholder, multiline);
  return createElement("TextInput", {
    ...common,
    // The mode is fixed at native creation, so a new mode is a new host element.
    key: props.multiline ? "multiline" : "single-line",
    focusable: props.focusable ?? true,
    reconcileInput,
    ...(props.multiline ? { multiline: multilineConfig(props) } : {}),
  });
}
export interface TextProps extends FocusProps<TextStyle>, AccessibilityProps {
  children?: ReactNode;
  style?: StyleInput<TextStyle>;
  /** As `ViewProps.hoverStyle`; on a nested Text it applies to that span only. */
  hoverStyle?: StyleInput<TextStyle>;
  /** As `ViewProps.pressedStyle`; on a nested Text it applies to that span only. */
  pressedStyle?: StyleInput<TextStyle>;
  /** As `ViewProps.selectedStyle`; on a nested Text it applies to that span only. */
  selectedStyle?: StyleInput<TextStyle>;
  /** As `ViewProps.inactiveStyle`; on a nested Text it applies to that span only. */
  inactiveStyle?: StyleInput<TextStyle>;
  /** Declares paragraph selection; nested Text stores it without effect. */
  selectable?: boolean;
  /** Maximum visible paragraph rows, 1 through 65535; inert on nested Text. */
  numberOfLines?: number;
  /** Native truncation; head/middle use tail for multiple rows or selectable Text. */
  ellipsizeMode?: "tail" | "middle" | "head" | "clip";
  hidden?: boolean;
  onPress?: () => void;
  /** As `ViewProps.onContextMenu`; on a nested Text it applies to that span. */
  onContextMenu?: (event: ContextMenuRequestEvent) => void;
}
/**
 * React Native's `Pressable` shape: a View with `onPress` and styles for its hovered
 * and pressed states. `style` takes a style, never React Native's function of
 * `{ pressed }`: that form needs a JS render per state change, and these states are
 * evaluated natively so they stay live while JS is busy.
 */
export interface PressableProps
  extends FocusProps<ViewStyle>,
    AccessibilityProps {
  children?: ReactNode;
  onPress?: () => void;
  /** As `ViewProps.onFileDrop`. */
  onFileDrop?: (event: FileDropEvent) => void;
  /** As `ViewProps.dropStyle`. */
  dropStyle?: StyleInput<ViewStyle>;
  /** As `ViewProps.onContextMenu`. */
  onContextMenu?: (event: ContextMenuRequestEvent) => void;
  style?: StyleInput<ViewStyle>;
  hoverStyle?: StyleInput<ViewStyle>;
  pressedStyle?: StyleInput<ViewStyle>;
  /** As `ViewProps.inactiveStyle`. */
  inactiveStyle?: StyleInput<ViewStyle>;
  hidden?: boolean;
}
export interface ScrollViewProps extends AccessibilityProps {
  children?: ReactNode;
  /** Scrolls along the horizontal axis instead of the vertical one. */
  horizontal?: boolean;
  /**
   * Style of the clipping viewport. Its `flexDirection` is overridden so the content
   * container lies along the scroll axis.
   */
  style?: StyleInput<ViewStyle>;
  /** Style of the inner View that holds the children and moves inside the viewport. */
  contentContainerStyle?: StyleInput<ViewStyle>;
}
// JSX reuses React-owned props in production; createElement copies them per host
// node and per alternate, which pushes large List updates over the heap budget.
export function View(props: ViewProps): ReactNode {
  return hostElement("View", props);
}
// The content container never shrinks along the scroll axis, as in React Native: a
// scroll container's flex items would otherwise shrink to fit its viewport.
const scrollStyles = StyleSheet.create({
  vertical: { flexDirection: "column" },
  horizontal: { flexDirection: "row" },
  verticalContent: { flexShrink: 0 },
  horizontalContent: { flexShrink: 0, flexDirection: "row" },
});
/** A View whose content scrolls natively; the offset never round-trips through JS. */
export function ScrollView(props: ScrollViewProps): ReactNode {
  const {
    children,
    horizontal: horizontalProp,
    style,
    contentContainerStyle,
    ...accessibility
  } = props;
  const horizontal = horizontalProp === true;
  return createElement(
    "View",
    {
      ...accessibility,
      style: [
        style,
        horizontal ? scrollStyles.horizontal : scrollStyles.vertical,
      ],
      scroll: horizontal ? "horizontal" : "vertical",
    },
    createElement(
      "View",
      {
        style: [
          horizontal
            ? scrollStyles.horizontalContent
            : scrollStyles.verticalContent,
          contentContainerStyle,
        ],
      },
      children,
    ),
  );
}
export function Text(props: TextProps): ReactNode {
  return hostElement("Text", props);
}
/** A View that presses; see `PressableProps`. Its role defaults to `"button"`. */
export function Pressable(props: PressableProps): ReactNode {
  return createElement("View", {
    ...props,
    focusable: props.focusable ?? true,
    accessibilityRole: props.accessibilityRole ?? "button",
  });
}

type OnError = (error: unknown, info: unknown) => void;

/** What `read` returns, or `fallback` if code of the value it reads throws. */
function attempt<Result>(read: () => Result, fallback: Result): Result {
  try {
    return read();
  } catch {
    return fallback;
  }
}

/** A thrown value as texts, whatever its getters do. */
function describeThrown(error: unknown) {
  if (!attempt(() => error instanceof Error, false))
    return {
      // Only an Error has a name to put before its message.
      name: "",
      message: attempt(() => String(error), "a value without a text"),
      stack: "",
    };
  const read = (key: "name" | "message" | "stack", fallback: string) =>
    attempt(() => {
      const value: unknown = (error as Error)[key];
      return value === undefined ? fallback : String(value);
    }, fallback);
  return {
    name: read("name", "Error"),
    message: read("message", ""),
    stack: read("stack", ""),
  };
}

/** Prints the uncaught errors whose tasks have not run; each is here until it has. */
const unreported = /* @__PURE__ */ new Set<() => void>();

/**
 * Development only: an uncaught error is thrown once more from a task of its own, where
 * native reports it, with React's component stack after its own under a heading `dekto dev`
 * looks for. That report takes the place of the console line of `report`, unless the session
 * stops before the task runs.
 */
function reportUncaught(
  host: Host,
  report: OnError,
  isStopped: () => boolean,
): OnError {
  return (error, info) => {
    // The engine's heap-exhaustion signal, not an error of the app.
    if (error === null) {
      report(error, info);
      return;
    }
    host.caught(error);
    const print = () => console.error("Dekto React error", error, info);
    if (isStopped()) {
      print();
      return;
    }
    unreported.add(print);
    // React calls this inside its commit, which must finish first.
    setImmediate(() => {
      if (!unreported.delete(print)) return;
      const { name, message, stack } = describeThrown(error);
      const { componentStack } = info as { componentStack: string | null };
      // A fresh Error: the app may hold, freeze or rethrow its own, and a thrown string has
      // no stack to extend.
      throw Object.assign(Error(message), {
        name,
        stack: `${stack}\ncomponent stack:${componentStack ?? ""}`,
      });
    });
  };
}

/** Per-runtime state is instantiated lazily so importing the package needs no host. */
function session(host: Host) {
  if (host.startup.version !== PROTOCOL_VERSION)
    throw new Error(
      `Dekto protocol mismatch: expected ${PROTOCOL_VERSION}, received ${host.startup.version}`,
    );
  host.acknowledge({ version: PROTOCOL_VERSION });
  let stopped = false;
  const priority = { current: NoEventPriority };
  let nextMenuToken = 0;
  const declarations = new Map<
    number,
    ReturnType<typeof createWindowDeclarations>
  >();
  const emitter = createEmitter(
    host,
    fatal,
    () => stopped,
    (ops) => {
      for (const declaration of declarations.values()) declaration.flush(ops);
    },
  );
  const { live } = emitter;
  const roots = new Map<number, ReturnType<typeof makeRoot>>();
  function fatal(error: unknown): void {
    if (stopped) return;
    stopped = true;
    if (process.env.NODE_ENV !== "production") {
      // No task runs any more.
      for (const print of unreported) print();
      unreported.clear();
    }
    console.error(fatalMessage(error));
  }
  const config = createHostConfig(emitter, priority);
  const flushCommit = config.resetAfterCommit;
  config.resetAfterCommit = () => {
    flushCommit();
    // Only active gestures are visited; idle sliders add no per-commit tree work.
    for (const [slider, complete] of emitter.sliding) {
      if (!hiddenTarget(slider)) continue;
      emitter.sliding.delete(slider);
      const value = slider.native.value;
      const callback = slider.props.onSlidingComplete ?? complete;
      // React is still committing: callbacks may update state only after it exits.
      queueMicrotask(() => {
        if (!stopped && slider.id !== null && live.has(slider.id))
          dispatchAtPriority(
            "discrete",
            priority,
            () => callback(value),
            (callback) => reconciler.flushSyncFromReconciler(callback),
          );
      });
    }
  };
  const reconciler = Reconciler(config);
  host.listen({
    fatal,
    event(event) {
      if (stopped) return;
      if (event.kind === "menu_select") {
        const handler = declarations.get(event.node)?.handler(event.item);
        if (handler)
          dispatchAtPriority(event.priority, priority, handler, (callback) =>
            reconciler.flushSyncFromReconciler(callback),
          );
        return;
      }
      const instance = live.get(event.node);
      if (!instance) return;
      // Snapshots synchronize retained edit state even after a hide, and a range
      // posted just before a hide still updates the reservoir; interaction events
      // queued before a hide must still be dropped.
      if (
        event.kind !== "blur" &&
        event.kind !== "change_text" &&
        event.kind !== "value_change" &&
        event.kind !== "list_range" &&
        event.kind !== "selection_change" &&
        event.kind !== "split_change" &&
        // A closing layer must still be removed when it is hidden, or it would stay
        // mounted with nothing left to dismiss it.
        event.kind !== "dismiss" &&
        hiddenTarget(instance)
      )
        return;
      if (instance.type === "Raw") return;
      const props = instance.props;
      let handler: (() => void) | undefined;
      switch (event.kind) {
        case "image_load_start":
        case "image_load":
        case "image_error":
          if (instance.type !== "Image" || instance.request !== event.request)
            return;
          if (event.kind === "image_load_start") handler = props.onLoadStart;
          else if (event.kind === "image_load" && props.onLoad) {
            const callback = props.onLoad;
            handler = () =>
              callback({ width: event.width, height: event.height });
          } else if (event.kind === "image_error" && props.onError) {
            const callback = props.onError;
            handler = () => callback({ code: event.code });
          }
          break;
        case "value_change": {
          if (instance.type !== "Slider" && instance.type !== "Stepper") break;
          instance.native = { value: event.value, revision: event.revision };
          const callback = event.sync ? undefined : props.onValueChange;
          const reconcile = owesInputRequest(instance)
            ? props.reconcileInput
            : undefined;
          if (callback || reconcile)
            handler = () => {
              try {
                callback?.(event.value);
              } finally {
                reconcile?.();
              }
            };
          break;
        }
        case "slide_start": {
          if (
            instance.type !== "Slider" ||
            emitter.sliding.has(instance) ||
            !(props.onSlidingStart || props.onSlidingComplete)
          )
            break;
          emitter.sliding.set(instance, props.onSlidingComplete ?? (() => {}));
          const value = instance.native.value;
          const callback = props.onSlidingStart;
          if (callback) handler = () => callback(value);
          break;
        }
        case "slide_end": {
          if (instance.type !== "Slider") break;
          const started = emitter.sliding.get(instance);
          const complete = started && (props.onSlidingComplete ?? started);
          emitter.sliding.delete(instance);
          const value = instance.native.value;
          if (complete) handler = () => complete(value);
          break;
        }
        case "list_range": {
          const callback = props.onListRange;
          if (instance.type !== "View" || !callback) break;
          // Only the window fields: node, kind and priority are not part of a request.
          const request = {
            revision: event.revision,
            start: event.start,
            end: event.end,
            focus: event.focus,
            drag: event.drag,
          };
          handler = () => callback(request);
          break;
        }
        case "selection_change": {
          const callback = props.onListSelectionChange;
          if (instance.type !== "View" || !callback) break;
          const snapshot = {
            revision: event.revision,
            rows_revision: event.rows_revision,
            ranges: event.ranges,
            anchor: event.anchor,
            cursor: event.cursor,
            sync: event.sync,
          };
          handler = () => callback(snapshot);
          break;
        }
        case "split_change": {
          if (instance.type !== "View" || !props.split) break;
          // Null prototype: pane ids are application strings such as "__proto__".
          const panes: Record<string, SplitPaneState> = Object.create(null);
          const collapses: (() => void)[] = [];
          // Observed state updates for every pane before any callback runs.
          for (const entry of event.panes) {
            const pane = live.get(entry.node);
            // Only panes this split owns now; a moved or foreign node is skipped.
            if (pane?.type !== "View" || pane.parent !== instance) continue;
            const handle = pane.props.splitPaneHandle;
            if (!handle) continue;
            panes[handle.id] = { size: entry.size, collapsed: entry.collapsed };
            if (handle.collapsed === entry.collapsed) continue;
            handle.collapsed = entry.collapsed;
            const callback = pane.props.onSplitPaneCollapsedChange;
            if (callback) collapses.push(() => callback(entry.collapsed));
          }
          const callback = props.onSplitChange;
          if (callback || collapses.length)
            handler = () => {
              let failure: { error: unknown } | undefined;
              // One failing callback must not starve the others of this snapshot.
              for (const collapse of collapses)
                try {
                  collapse();
                } catch (error) {
                  failure ??= { error };
                }
              try {
                callback?.(panes, { active: event.active });
              } catch (error) {
                failure ??= { error };
              }
              if (failure) throw failure.error;
            };
          break;
        }
        case "row_action": {
          const row = emitter.live.get(event.row);
          const callback = props.onListRowAction;
          // As for reorder: only a wrapper of this list at its committed index.
          if (
            instance.type === "View" &&
            callback &&
            row?.type === "View" &&
            row.parent === instance &&
            row.props.rowIndex === event.index
          )
            handler = () => callback(event.index);
          break;
        }
        case "disclosure": {
          const callback = props.onListDisclosure;
          if (instance.type !== "View" || !callback) break;
          // Only the intent fields: node, kind and priority are routing.
          const intent = {
            rows_revision: event.rows_revision,
            index: event.index,
            action: event.action,
            recursive: event.recursive,
            input: event.input,
          };
          handler = () => callback(intent);
          break;
        }
        case "drop_files": {
          const callback = props.onFileDrop;
          if (instance.type === "View" && callback)
            handler = () =>
              callback({
                x: event.x,
                y: event.y,
                total: event.total,
                files: event.files.map((file) => ({
                  ...file,
                  handle:
                    file.handle as import("./events.js").DroppedFileHandle,
                })),
              });
          break;
        }
        case "reorder": {
          const row = emitter.live.get(event.row);
          const callback = props.onReorder;
          if (
            instance.type === "View" &&
            callback &&
            row?.type === "View" &&
            row.parent === instance &&
            row.props.reorderIndex === event.from
          )
            handler = () =>
              callback({ from: event.from, to: event.to, input: event.input });
          break;
        }
        case "press":
          handler = props.onPress;
          break;
        case "toolbar_overflow": {
          const callback = props.onToolbarOverflow;
          if (instance.type !== "View" || !callback) break;
          const items: ToolbarItemHandle[] = [];
          // Only items that are still this button's siblings; a moved, destroyed or
          // foreign node is skipped, as split_change skips foreign panes.
          for (const node of event.items) {
            const item = live.get(node);
            if (item?.type !== "View" || item.parent !== instance.parent)
              continue;
            const handle = item.props.toolbarItemHandle;
            if (handle) items.push(handle);
          }
          if (items.length) handler = () => callback(items);
          break;
        }
        case "context_menu": {
          const callback = props.onContextMenu;
          if (callback)
            handler = () =>
              callback({ nativeEvent: { pageX: event.x, pageY: event.y } });
          break;
        }
        case "change_text": {
          if (instance.type !== "TextInput") break;
          instance.native = {
            text: event.text,
            revision: event.revision,
            selection: event.selection,
            composing: event.composing !== null,
          };
          // A sync snapshot only answers a request; it is never a user edit.
          const callback = event.sync ? undefined : props.onChangeText;
          const reconcile = owesInputRequest(instance)
            ? props.reconcileInput
            : undefined;
          if (!callback && !reconcile) break;
          handler = () => {
            try {
              callback?.(event.text, {
                revision: event.revision,
                selection: event.selection,
                composing: event.composing,
              });
            } finally {
              // Joins the handler's own updates: one commit, one batch.
              reconcile?.();
            }
          };
          break;
        }
        case "submit":
          if (instance.type === "TextInput") handler = props.onSubmit;
          break;
        case "request_close":
          handler = props.onRequestClose;
          break;
        case "show":
          handler = props.onShow;
          break;
        case "dismiss":
          handler = props.onDismiss;
          break;
        case "focus":
          handler = props.onFocus;
          break;
        case "blur":
          handler = props.onBlur;
          break;
        case "key_down": {
          const callback = props.onKeyDown;
          if (callback)
            handler = () =>
              callback({
                key: event.key,
                modifiers: event.modifiers,
                repeat: event.repeat,
              });
          break;
        }
        case "key_up": {
          const callback = props.onKeyUp;
          if (callback)
            handler = () =>
              callback({ key: event.key, modifiers: event.modifiers });
          break;
        }
      }
      if (!handler) return;
      dispatchAtPriority(event.priority, priority, handler, (callback) =>
        reconciler.flushSyncFromReconciler(callback),
      );
    },
  });
  function makeRoot(rootId: number) {
    if (!host.startup.roots.includes(rootId))
      throw new Error(`Unknown native root ${rootId}`);
    const declaration = createWindowDeclarations(rootId, () => {
      if (!Number.isSafeInteger(nextMenuToken))
        throw new Error("Menu token space exhausted; restart runtime");
      return nextMenuToken++;
    });
    declarations.set(rootId, declaration);
    const container: RootNode = {
      type: "Root",
      id: rootId,
      first: null,
      last: null,
    };
    const portal: RootPortal = (children) =>
      reconciler.createPortal(children, container, null);
    const report: OnError = (error, info) => {
      // Before logging: under heap exhaustion the log itself may fail to allocate.
      host.caught(error);
      if (error === null)
        console.error(
          "Dekto React error: out of memory (JS heap exhausted; engine threw null)",
        );
      else console.error("Dekto React error", error, info);
    };
    const root = reconciler.createContainer(
      container,
      ConcurrentRoot,
      null,
      false,
      null,
      "",
      process.env.NODE_ENV === "production"
        ? (error, info) => {
            report(error, info);
            // React has unmounted the root. Thrown again, as it is, from a task of its
            // own, it ends the session as any uncaught exception does, and its window
            // says so; `null` stops the session itself.
            if (error !== null)
              setImmediate(() => {
                throw error;
              });
          }
        : reportUncaught(host, report, () => stopped),
      report,
      report,
      null,
    );
    return {
      render(element: ReactNode): void {
        if (stopped) throw new Error("Dekto session stopped; restart runtime");
        reconciler.updateContainer(
          createElement(
            WindowDeclarationsContext.Provider,
            { value: declaration },
            createElement(
              RootPortalContext.Provider,
              { value: portal },
              element,
            ),
          ),
          root,
          null,
          null,
        );
      },
      unmount(): void {
        this.render(null);
      },
    };
  }
  return {
    dispatchServiceCallback(callback: () => void): void {
      if (stopped) throw new Error("Dekto session stopped; restart runtime");
      let failed = false;
      let failure: unknown;
      dispatchAtPriority(
        "discrete",
        priority,
        () => {
          try {
            callback();
          } catch (error) {
            failed = true;
            failure = error;
          }
        },
        (handler) => reconciler.flushSyncFromReconciler(handler),
      );
      // The Promise facade must reject callback failures; event dispatch normally logs them.
      if (failed) throw failure;
    },
    createRoot(rootId: number) {
      let root = roots.get(rootId);
      if (!root) {
        root = makeRoot(rootId);
        roots.set(rootId, root);
      }
      return root;
    },
  };
}
let current: ReturnType<typeof session> | undefined;
export function createRoot(rootId: number) {
  current ??= session(globalThis.__dekto);
  return current.createRoot(rootId);
}
export function render(element: ReactNode): void {
  const rootId = globalThis.__dekto.startup.roots[0];
  if (rootId === undefined)
    throw new Error("Dekto startup has no native roots");
  createRoot(rootId).render(element);
}

/** Runs service callbacks with the same discrete priority and commit flush as input. */
export function dispatchServiceCallback(callback: () => void): void {
  current ??= session(globalThis.__dekto);
  current.dispatchServiceCallback(callback);
}
