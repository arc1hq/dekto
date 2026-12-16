import { createElement, type ReactNode, type Ref, useReducer } from "react";
import { jsx } from "react/jsx-runtime";
import type { AccessibilityProps } from "./accessibility.js";
import type {
  ContextMenuRequestEvent,
  FileDropEvent,
  LayoutProps,
} from "./events.js";
import type {
  FocusProps,
  FocusTargetProps,
  PressFocusable,
  ViewHandle,
} from "./focus-props.js";
import {
  type AccessibilityRole,
  type ChangeTextEvent,
  MAX_MULTILINE_LINES,
  MAX_SCROLL_OFFSET,
  MAX_TEXT_BYTES,
  type Multiline,
} from "./protocol.js";
import type { RequestScroll } from "./shadow-tree.js";
import {
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";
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

export interface ViewProps
  extends FocusProps<ViewStyle, PressFocusable>,
    FocusTargetProps,
    LayoutProps,
    AccessibilityProps {
  /** Declares a native window drag region; omit to disable. */
  windowDrag?: true;
  /**
   * Draws the system's focus ring round this View, in its corner radius, while the focus
   * shows: after a key reached it, never after a click. For a control of your own, declare
   * it on the focusable View itself, or, when the ring goes round only a part of it such
   * as a checkbox's box, on its first child. Give a View with `focusGroup` the ring and it
   * goes round the whole group while one of its children has the focus; when that group's
   * `accessibilityRole` is `"grid"`, as a calendar's is, after a click too. The ring is painted
   * over the edge and takes no room, so no border has to be reserved, and the focus moves
   * with no JS and no layout. It is not drawn while the focused View has a `focusStyle`.
   */
  focusRing?: boolean;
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
   * Applied natively over `style` and the hover and pressed overlays while this View's
   * window is not key (another window or app is active) or the View is behind an open
   * Sheet, as AppKit dims toolbar content.
   * A click that makes the window key shows `pressedStyle` as soon as it is. It comes and
   * goes in one frame, whatever transition `style` has. Evaluated natively, so it follows
   * activation while JS is busy.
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
export interface ImageProps
  extends FocusProps<ViewStyle>,
    LayoutProps,
    AccessibilityProps {
  ref?: Ref<ViewHandle>;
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
    FocusTargetProps,
    LayoutProps,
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
  /**
   * Without a background, border or corner radius here, the field draws the Mac's
   * text-field frame: its line and fill, 13-point text and room around it. Any one of those
   * keys takes the whole frame off, and `borderWidth: 0` leaves a bare input. A font size,
   * line height or padding replaces the frame's own; one padding key replaces all four sides.
   */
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
  /**
   * Called on the key that submits. While an input method composes, its keys go to it, so
   * the Enter that accepts Japanese or Chinese text does not submit. A submit that does come
   * then ends the composition first, and `onChangeText` has the whole text before it.
   */
  onSubmit?: () => void;
}
/** A single-line input: Enter submits and never inserts a newline. */
export interface SingleLineTextInputProps extends TextInputCommonProps {
  multiline?: false;
  numberOfLines?: never;
  maxNumberOfLines?: never;
  /** Enter always submits on a single-line input; `"submit"` is accepted for parity. */
  submitBehavior?: "submit";
  /**
   * Hides the text, as a password or key field does: each character shows as a bullet,
   * Copy and Cut do nothing, and VoiceOver announces a secure field without its value.
   * Defaults to false. It may change at any time; the text, caret and undo history stay.
   * `onChangeText` still receives the real text. Any truthy value hides it, and beside
   * `multiline` it throws a TypeError at render.
   */
  secureTextEntry?: boolean;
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
  secureTextEntry?: never;
}
/**
 * TextInput props. The `multiline` discriminant keeps line counts and
 * `submitBehavior="newline"` off a single-line input, and `secureTextEntry` off a
 * multiline one.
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
    secureTextEntry,
    ...common
  } = props;
  // Never a field that shows the text it was asked to hide.
  if (secureTextEntry && props.multiline)
    throw new TypeError("TextInput secureTextEntry cannot be multiline");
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
    // Always declared, so a stray `secure` in untyped props never reaches native.
    secure: secureTextEntry,
    ...(props.multiline ? { multiline: multilineConfig(props) } : {}),
  });
}
export interface TextProps
  extends FocusProps<TextStyle, PressFocusable>,
    FocusTargetProps,
    LayoutProps,
    AccessibilityProps {
  children?: ReactNode;
  style?: StyleInput<TextStyle>;
  /** As `ViewProps.hoverStyle`; on a nested Text it applies to that span only. */
  hoverStyle?: StyleInput<TextStyle>;
  /**
   * As `ViewProps.pressedStyle`. It also applies while the View this Text sits directly in
   * is held, unless the Text has an `onPress`: that is how a button darkens its title. On a
   * nested Text it applies to that span only, and needs a press there.
   */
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
  extends FocusProps<ViewStyle, PressFocusable>,
    FocusTargetProps,
    LayoutProps,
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
  /** As `ViewProps.focusRing`: the system's focus ring round the Pressable. */
  focusRing?: boolean;
  hidden?: boolean;
}
/** What a ref on a ScrollView holds. After unmount both methods do nothing. */
export interface ScrollViewHandle {
  /**
   * Moves the content to a distance in points from its start, on the axis the ScrollView
   * scrolls when you call it; the other one is ignored, and without a value for its own
   * axis nothing moves. Native stops at the end of the content. A value that is not a
   * finite number throws a TypeError, and a negative one counts as 0.
   *
   * The request goes with the commit the call starts or joins, as `ViewHandle.focus` does,
   * and of several for one ScrollView the last wins. `animated` (default false, unlike
   * React Native) moves over a quarter of a second, in Rust.
   */
  scrollTo(params: { x?: number; y?: number; animated?: boolean }): void;
  /** Moves to the end of the content, the content of the same commit included. */
  scrollToEnd(params?: { animated?: boolean }): void;
}
/** `onLayout` reports the viewport, not the content. */
export interface ScrollViewProps extends LayoutProps, AccessibilityProps {
  children?: ReactNode;
  ref?: Ref<ScrollViewHandle>;
  /**
   * Keeps the view at its end while its content or its size changes, as a chat does, in
   * the frame that draws the change. Scrolling towards the start stops it, and returning
   * to the end or `scrollToEnd()` resumes it. Native does this without JS.
   */
  stickToEnd?: boolean;
  /**
   * Called with false when the view leaves its end and with true when it is back, however
   * it moved and with or without `stickToEnd`: once per crossing, never per frame. Start
   * from true: a view that opens at its end sends nothing.
   */
  onAtEndChange?: (atEnd: boolean) => void;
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
/** A coordinate of `scrollTo`, in the range native takes. */
function scrollOffset(
  name: "x" | "y",
  value: number | undefined,
): number | undefined {
  if (value === undefined) return value;
  if (!Number.isFinite(value))
    throw new TypeError(`scrollTo ${name} must be a finite number`);
  return Math.min(Math.max(value, 0), MAX_SCROLL_OFFSET);
}
/** The wire takes no undefined `animated`, and only a boolean. */
const animation = (animated: boolean | undefined) =>
  animated ? ({ animated: true } as const) : {};
const scrollHandle = (request: RequestScroll): ScrollViewHandle => ({
  scrollTo({ x, y, animated }) {
    request((scroll) => {
      const left = scrollOffset("x", x);
      const top = scrollOffset("y", y);
      const offset = scroll === "horizontal" ? left : top;
      return offset === undefined
        ? undefined
        : { offset, ...animation(animated) };
    });
  },
  scrollToEnd({ animated } = {}) {
    request(() => ({ end: true, ...animation(animated) }));
  },
});
/** A View whose content scrolls natively; the offset never round-trips through JS. */
export function ScrollView(props: ScrollViewProps): ReactNode {
  const {
    children,
    horizontal: horizontalProp,
    style,
    contentContainerStyle,
    ...viewport
  } = props;
  const horizontal = horizontalProp === true;
  return createElement(
    "View",
    {
      ...viewport,
      createHandle: scrollHandle,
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
