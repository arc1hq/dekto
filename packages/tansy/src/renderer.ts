import { createElement, type ReactNode, useReducer } from "react";
import { jsx } from "react/jsx-runtime";
import Reconciler from "react-reconciler";
import { ConcurrentRoot, NoEventPriority } from "react-reconciler/constants.js";
import type { AccessibilityProps } from "./accessibility.js";
import { dispatchAtPriority } from "./events.js";
import { fatalMessage } from "./fatal.js";
import type { FocusProps } from "./focus-props.js";
import type { Host } from "./host.js";
import { createHostConfig } from "./host-config.js";
import { type RootPortal, RootPortalContext } from "./modal.js";
import { createEmitter, owesInputRequest } from "./op-emitter.js";
import { type ChangeTextEvent, PROTOCOL_VERSION } from "./protocol.js";
import type { ChildNode, Node, RootNode } from "./shadow-tree.js";
import {
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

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
    if (ancestor.hidden || (ancestor.type !== "Raw" && ancestor.props.hidden))
      return true;
  return false;
}

export interface ViewProps extends FocusProps<ViewStyle>, AccessibilityProps {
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
  hidden?: boolean;
  onPress?: () => void;
}
/** Uncontrolled single-line native input; later defaultValue changes are ignored. */
export interface ImageProps extends FocusProps<ViewStyle>, AccessibilityProps {
  source: import("./protocol.js").ImageSource;
  resizeMode?: import("./protocol.js").ResizeMode;
  style?: StyleInput<ViewStyle>;
  hoverStyle?: StyleInput<ViewStyle>;
  pressedStyle?: StyleInput<ViewStyle>;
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
export interface TextInputProps
  extends FocusProps<TextStyle>,
    AccessibilityProps {
  /** Initial text of an uncontrolled input, never the live edit buffer. */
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
  editable?: boolean;
  /**
   * Inclusive UTF-16 length limit, at most MAX_TEXT_BYTES, on what is added. Like a
   * browser `maxlength`, lowering it below the current text keeps that text; typing
   * is then refused and deleting allowed until the text fits. A controlled `value`
   * longer than the limit is an error.
   */
  maxLength?: number;
  style?: StyleInput<TextStyle>;
  hoverStyle?: StyleInput<TextStyle>;
  pressedStyle?: StyleInput<TextStyle>;
  hidden?: boolean;
  onChangeText?: (
    text: string,
    metadata: Omit<ChangeTextEvent, "text" | "sync">,
  ) => void;
  onSubmit?: () => void;
}
/** A fresh state object, so every dispatch re-renders. */
const renew = (_: object) => ({});
/** A focusable single-line leaf edited natively; see `TextInputProps.value`. */
export function TextInput(props: TextInputProps): ReactNode {
  // Lets a native snapshot start a commit for this input alone, so a controlled
  // value is reasserted even when the application's state did not change.
  const [, reconcileInput] = useReducer(renew, {});
  return createElement("TextInput", {
    ...props,
    focusable: props.focusable ?? true,
    reconcileInput,
  });
}
export interface TextProps extends FocusProps<TextStyle>, AccessibilityProps {
  children?: ReactNode;
  style?: StyleInput<TextStyle>;
  /** As `ViewProps.hoverStyle`; on a nested Text it applies to that span only. */
  hoverStyle?: StyleInput<TextStyle>;
  /** As `ViewProps.pressedStyle`; on a nested Text it applies to that span only. */
  pressedStyle?: StyleInput<TextStyle>;
  hidden?: boolean;
  onPress?: () => void;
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
  style?: StyleInput<ViewStyle>;
  hoverStyle?: StyleInput<ViewStyle>;
  pressedStyle?: StyleInput<ViewStyle>;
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
/** Per-runtime state is instantiated lazily so importing the package needs no host. */
function session(host: Host) {
  if (host.startup.version !== PROTOCOL_VERSION)
    throw new Error(
      `Tansy protocol mismatch: expected ${PROTOCOL_VERSION}, received ${host.startup.version}`,
    );
  host.acknowledge({ version: PROTOCOL_VERSION });
  let stopped = false;
  const priority = { current: NoEventPriority };
  const emitter = createEmitter(host, fatal, () => stopped);
  const { live } = emitter;
  const roots = new Map<number, ReturnType<typeof makeRoot>>();
  function fatal(error: unknown): void {
    if (stopped) return;
    stopped = true;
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
          if (instance.type !== "Slider") break;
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
          };
          handler = () => callback(request);
          break;
        }
        case "press":
          handler = props.onPress;
          break;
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
    const container: RootNode = {
      type: "Root",
      id: rootId,
      first: null,
      last: null,
    };
    const portal: RootPortal = (children) =>
      reconciler.createPortal(children, container, null);
    const report = (error: unknown, info: unknown) => {
      // Before logging: under heap exhaustion the log itself may fail to allocate.
      host.caught(error);
      console.error("Tansy React error", error, info);
    };
    const root = reconciler.createContainer(
      container,
      ConcurrentRoot,
      null,
      false,
      null,
      "",
      report,
      report,
      report,
      null,
    );
    return {
      render(element: ReactNode): void {
        if (stopped) throw new Error("Tansy session stopped; restart runtime");
        reconciler.updateContainer(
          createElement(RootPortalContext.Provider, { value: portal }, element),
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
  current ??= session(globalThis.__tansy);
  return current.createRoot(rootId);
}
export function render(element: ReactNode): void {
  const rootId = globalThis.__tansy.startup.roots[0];
  if (rootId === undefined)
    throw new Error("Tansy startup has no native roots");
  createRoot(rootId).render(element);
}
