import type { KeyEvent, KeyUpEvent } from "./protocol.js";
import type { StyleInput, TextStyle, ViewStyle } from "./style.js";

/** Native focus and keyboard behavior shared by host components. */
export interface FocusProps<Style extends ViewStyle | TextStyle> {
  /** Enables native pointer focus and Tab traversal; inline Text ignores it. */
  focusable?: boolean;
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
