import type { Ref } from "react";
import type { KeyEvent, KeyUpEvent } from "./protocol.js";
import type { StyleInput, TextStyle, ViewStyle } from "./style.js";

/** `focusable` of a View, Text or Pressable. */
export type PressFocusable = boolean | "keyboard";

/** Native focus and keyboard behavior shared by host components. */
export interface FocusProps<
  Style extends ViewStyle | TextStyle,
  Focusable extends PressFocusable = boolean,
> {
  /**
   * Enables native pointer focus and Tab traversal; inline Text ignores it. A View, Text
   * or Pressable also takes `"keyboard"`: Tab and `focus()` reach it, but a click leaves
   * the focus where it is. Dekto's own buttons, toggles, segments, pickers, disclosure
   * headers and toolbar items use it, so a click on one does not take the caret out of a
   * field, and the field gets no `onBlur`.
   */
  focusable?: Focusable;
  /** Called when this node gains native focus. */
  onFocus?: () => void;
  /** Called when this live node loses native focus. */
  onBlur?: () => void;
  /** Receives native key-down events while this node is focused. */
  onKeyDown?: (event: KeyEvent) => void;
  /** Receives the release of a key routed to this node. */
  onKeyUp?: (event: KeyUpEvent) => void;
  /**
   * Applied while focus-visible, before hover and pressed overlays. An editable
   * single-line TextInput also shows it after a click while it holds focus in an
   * active window, as AppKit rings a text field.
   */
  focusStyle?: StyleInput<Style>;
}

/** What a ref on a View, Text, Image, TextInput, Pressable or focusable control holds. */
export interface ViewHandle {
  /**
   * Asks native to focus this element, with the commit the call starts or joins: a state
   * change made in the same handler goes first. Ignored after unmount, and while the
   * element cannot take focus: it is hidden, not focusable or behind a modal. Never
   * raises a window. `onFocus` reports success.
   */
  focus(): void;
  /** Asks native to drop focus if this element has it; otherwise does nothing. */
  blur(): void;
  /**
   * Whether native's latest focus or blur event for this element was a focus, so it is
   * still false right after `focus()`. False after unmount.
   */
  isFocused(): boolean;
}

/** Programmatic focus of an element that can take it. */
export interface FocusTargetProps {
  /** Holds a handle on the element that takes this component's focus while it is mounted. */
  ref?: Ref<ViewHandle>;
  /**
   * Focuses the element when it mounts, in place of the first focusable one of a Modal,
   * Sheet or Window that opens with it. The last one mounted in a window wins. Read once:
   * a later change does nothing, nor does showing an element that mounted hidden.
   */
  autoFocus?: boolean;
}
