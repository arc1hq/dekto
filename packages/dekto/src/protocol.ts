/** Every wire change requires a matching native version. */
export const PROTOCOL_VERSION = 69 as const;
/** Largest finite magnitude accepted for slider numbers (fractions are legal). */
export const MAX_SLIDER_NUMBER = Number.MAX_SAFE_INTEGER;
export type NodeId = number;
export type Direction = "row" | "column";
/** Native transition curves; these are not CSS cubic-bezier curves. */
export type TransitionEasing =
  | "linear"
  | "ease_in"
  | "ease_out"
  | "ease_in_out";
/** Longest accepted `transition_duration`, in milliseconds. */
export const MAX_TRANSITION_DURATION_MS = 10_000;
/** Smallest accepted `aspect_ratio` (2^-24): at most 2^24 times taller than wide. */
export const MIN_ASPECT_RATIO = 2 ** -24;
/** Largest accepted `aspect_ratio` (2^24): at most 2^24 times wider than tall. */
export const MAX_ASPECT_RATIO = 2 ** 24;
/** Largest accepted shadow `blur`, in logical points (v64). */
export const MAX_SHADOW_BLUR = 256;
/** Largest accepted shadow offset magnitude per axis, in logical points (v64). */
export const MAX_SHADOW_OFFSET = 1024;
export type Justify =
  | "start"
  | "center"
  | "end"
  | "space_between"
  | "space_around"
  | "space_evenly";
export type Align = "start" | "center" | "end" | "stretch";
/** Whether a container lays its children on one line or wraps them onto more. */
export type FlexWrap = "no_wrap" | "wrap";
/** How a wrapping container distributes its lines along its cross axis. */
export type AlignContent = Justify | "stretch";
/** One item's cross-axis alignment; `auto` follows its parent's `align`. */
export type AlignSelf = "auto" | "start" | "center" | "end" | "stretch";
export type TextAlign = "start" | "center" | "end";
export type FontWeight = "normal" | "medium" | "semibold" | "bold";
/** The two generic families. */
export type GenericFontFamily = "system" | "monospace";
/**
 * A generic family or the name of a family the session declares in `Startup.fonts`
 * (v67): an ASCII letter, then ASCII letters, digits, `-` or `_`, at most
 * `MAX_FONT_FAMILY_BYTES`, never a case variant of a generic name. Decode refuses a
 * name the session does not declare.
 */
export type FontFamily = GenericFontFamily | string;
/** Upright or italic face (v61); there is no oblique. */
export type FontStyle = "normal" | "italic";
/** Digit advances (v62): the font's own, or one for every digit (`tnum`). */
export type FontNumericSpacing = "proportional" | "tabular";
/** Lines under or through text (v61); `none` cancels an enclosing span's. */
export type TextDecorationLine =
  | "none"
  | "underline"
  | "line_through"
  | "underline_line_through";
export type Overflow = "visible" | "hidden";
/** Pointer cursor over a node and its descendants, innermost first. */
export type Cursor = "default" | "pointer" | "text";
/** Scroll axes of a View; the offset is native state, never a prop. */
export type Scroll = "none" | "vertical" | "horizontal" | "both";
/** Closed accessibility role catalogue; `none` hides an implicit role. */
export type AccessibilityRole =
  | "none"
  | "button"
  | "link"
  | "text"
  | "header"
  | "image"
  | "checkbox"
  | "switch"
  | "radio"
  | "radiogroup"
  | "tab"
  | "tablist"
  | "tabpanel"
  | "list"
  | "menu"
  | "menuitem"
  | "menuitemcheckbox"
  | "menuitemradio"
  | "toolbar"
  | "alert"
  | "searchbox"
  | "textbox"
  | "dialog"
  | "alertdialog"
  | "combobox"
  | "progressbar"
  | "grid";
/** Declared widget state; `false` disabled/busy equal absence. */
export interface AccessibilityState {
  disabled?: boolean;
  selected?: boolean;
  checked?: boolean | "mixed";
  expanded?: boolean;
  busy?: boolean;
}
/** Maximum UTF-8 bytes of an accessibility label, hint, tooltip or value text. */
export const MAX_ACCESSIBILITY_TEXT_BYTES = 4096;
/**
 * A control's text (v25) and/or numeric range (v26). Empty text is absent;
 * an all-zero range remains a real value. Numeric zeros are canonicalized.
 */
export interface AccessibilityValue {
  text?: string;
  /** Numeric keys are all present or all absent; finite safe magnitude, min <= now <= max. */
  now?: number;
  min?: number;
  max?: number;
}
/**
 * Whole-object accessibility declaration. Every field is optional; an empty label,
 * hint, tooltip or value, and an empty object, equal absence. No layout or paint
 * effect; a tooltip (v25) only decides whether the node takes hover.
 */
export interface Accessibility {
  live?: "polite" | "assertive";
  role?: AccessibilityRole;
  label?: string;
  hint?: string;
  tooltip?: string;
  value?: AccessibilityValue;
  hidden?: boolean;
  state?: AccessibilityState;
}
/** Sparse logical row classification. Ordinary explicit items must stick. */
export type ListRowMetadata = { index: number } & (
  | { kind: "item"; sticky: true }
  | { kind: "header"; sticky?: true }
  | { kind: "decoration"; sticky?: never }
);
/** Maximum entries per list metadata declaration. */
export const MAX_LIST_METADATA_ENTRIES = 65_536;
/** Submitted entries per batch, counting repeated replacements. */
export const MAX_BATCH_LIST_METADATA_ENTRIES = 262_144;
/** Reserved retained-tree metadata budget, enforced by SEC-2. */
export const MAX_TOTAL_LIST_METADATA_ENTRIES = 262_144;
/** Exclusive fixed or naturally measured native list declaration. */
export type ListConfig = {
  axis: "vertical" | "horizontal";
  windowed?: true;
  reorder?: true;
  /** Outline mode; core rejects horizontal, unselectable, reorderable or metadata-carrying outline lists at apply. */
  outline?: true;
  selection?: SelectionConfig;
  row_metadata?: ListRowMetadata[];
  overscan?: number;
  /** As `Props.stick_to_end`, for the list's own axis (v69); default false. */
  stick_to_end?: boolean;
} & (
  | { item_extent: number; estimated_item_extent?: never }
  | { estimated_item_extent: number; item_extent?: never }
);
/** Native appearance and disappearance animation of a modal layer. */
export type LayerAnimation = "none" | "fade" | "slide";
/**
 * View-only overlay declaration: exactly one variant key. A layer View must be a
 * direct child of a root. Modal `animation` defaults to "none"; modal/sheet `open`
 * defaults to true. Sheet motion is native and has no wire animation choice.
 */
export type Layer =
  | { modal: { animation?: LayerAnimation; open?: boolean } }
  | { sheet: { open?: boolean } }
  | { popover: PopoverLayer };
/** Range-checked identity or two finite bounded window coordinates. */
export type PopoverAnchor = { node: NodeId } | { point: [number, number] };
/** Native popover declaration; absence selects each documented default. */
export interface PopoverLayer {
  anchor: PopoverAnchor;
  side?: "top" | "bottom" | "left" | "right";
  align?: "start" | "center" | "end";
  offset?: number;
  match_width?: boolean;
  navigation?: "menu" | "tab" | "none";
  /** Which item a menu-navigation popover focuses on open (v25); default `"first"`. */
  initial_focus?: "first" | "checked";
}
export type Length =
  | "auto"
  | { points: number; percent?: never }
  | { percent: number; points?: never };
/** A box offset: signed and finite, magnitude at most 2^24. */
export type SignedLength =
  | "auto"
  | { points: number; percent?: never }
  | { percent: number; points?: never };
export type Color = [number, number, number, number];
/** A colour macOS defines, which native reads for the window that draws it (HUE-1). */
export type SystemColor =
  | "label"
  | "secondary_label"
  | "tertiary_label"
  | "placeholder"
  | "link"
  | "separator"
  | "window_background"
  | "control_background"
  | "text_background"
  | "fill"
  | "accent"
  | "accent_pressed"
  | "selection"
  | "selected_label"
  | "destructive"
  | "destructive_pressed"
  | "focus_ring";
/**
 * A colour native resolves for its window (a style's, a slider's parts, a split's divider,
 * a chevron's ink): one colour, or the light one and then the dark one, which native
 * chooses between by the window's appearance, or a colour macOS defines (HUE-1).
 */
export type ColorValue =
  | Color
  | SystemColor
  | [number, number, number, number, number, number, number, number];
export type Edges = [number, number, number, number];
/** One margin edge (v60): finite signed points, or `"auto"` for a share of free space. */
export type MarginEdge = number | "auto";
/** Clockwise top, right, bottom, left. */
export type Margin = [MarginEdge, MarginEdge, MarginEdge, MarginEdge];
/** Border widths (v63): one for every side, or clockwise top, right, bottom, left. */
export type BorderWidth = number | Edges;
/**
 * Corner radii (v63): one for every corner, or clockwise from the top left: top left,
 * top right, bottom right, bottom left.
 */
export type BorderRadius = number | [number, number, number, number];
/** How border sides are stroked (v63); absent is solid. */
export type BorderStyle = "solid" | "dashed";
/**
 * One drop shadow (v64) under the box, following its border box and corner radii.
 * `color` carries React Native's `shadowOpacity` in its alpha; a zero alpha draws
 * nothing, which an overlay sends to remove its base's shadow.
 */
export interface Shadow {
  color: Color;
  /** Signed points, at most MAX_SHADOW_OFFSET either way; positive is right. */
  offset_x: number;
  /** Signed points, at most MAX_SHADOW_OFFSET either way; positive is down. */
  offset_y: number;
  /** Points in 0..=MAX_SHADOW_BLUR. */
  blur: number;
}
/** Clockwise top, right, bottom, left. */
export type Inset = [SignedLength, SignedLength, SignedLength, SignedLength];
export type Position = "relative" | "absolute";
/** Optional keys may be omitted; the decoder rejects explicit undefined. */
export interface Style {
  direction?: Direction;
  justify?: Justify;
  align?: Align;
  flex_wrap?: FlexWrap;
  /** Line distribution of a wrapping container; absent packs lines at the start. */
  align_content?: AlignContent;
  align_self?: AlignSelf;
  /** Width over height, in MIN_ASPECT_RATIO..=MAX_ASPECT_RATIO. */
  aspect_ratio?: number;
  gap?: number;
  /** The vertical gap, between rows; absent means `gap`. */
  row_gap?: number;
  /** The horizontal gap, between columns; absent means `gap`. */
  column_gap?: number;
  padding?: Edges;
  margin?: Margin;
  position?: Position;
  inset?: Inset;
  width?: Length;
  height?: Length;
  min_width?: Length;
  min_height?: Length;
  max_width?: Length;
  max_height?: Length;
  grow?: number;
  shrink?: number;
  basis?: Length;
  background?: ColorValue;
  border_width?: BorderWidth;
  border_color?: ColorValue;
  border_radius?: BorderRadius;
  border_style?: BorderStyle;
  opacity?: number;
  transition_duration?: number;
  transition_easing?: TransitionEasing;
  color?: ColorValue;
  font_size?: number;
  font_weight?: FontWeight;
  font_family?: FontFamily;
  font_style?: FontStyle;
  font_numeric_spacing?: FontNumericSpacing;
  line_height?: number;
  text_align?: TextAlign;
  text_decoration_line?: TextDecorationLine;
  text_decoration_color?: ColorValue;
  overflow?: Overflow;
  cursor?: Cursor;
  shadow?: Shadow;
}
/**
 * View-only native focus navigation declaration; omitted fields use native defaults.
 * `columns` (v47) makes the group a grid and requires orientation `both`.
 */
export type FocusGroup =
  | {
      orientation?: "horizontal" | "vertical";
      wrap?: boolean;
      activation?: "manual" | "automatic";
      columns?: never;
    }
  | {
      orientation?: "both";
      wrap?: boolean;
      activation?: "manual" | "automatic";
      /** Cells per row, an integer in 1..1024: Up/Down move this many cells. */
      columns?: number;
    };
/**
 * View props. `scroll` is View-only. The effective style is `style`, then `focus_style`
 * while focus-visible, then `hover_style` while hovered, then `pressed_style` while
 * pressed, then `inactive_style` while the window is not key (v53), then
 * `selected_style` while its row is selected and emphasized, then `drop_style` while it
 * is the resolved drop target, each field overriding the one before; native evaluates
 * every state, JS is never told.
 */
export interface Props {
  window_drag?: true;
  /** View-only: native draws the system's focus ring round this box (v69). */
  focus_ring?: true;
  drop?: { files: true };
  drop_style?: Style;
  selected_style?: Style;
  /**
   * Applied over `style` and the focus, hover and pressed overlays while the window is not
   * key (v53). View, Text, TextInput and Image only.
   */
  inactive_style?: Style;
  /** View-only native focus-group declaration. */
  focus_group?: FocusGroup;
  style?: Style;
  hover_style?: Style;
  focus_style?: Style;
  pressed_style?: Style;
  press?: boolean;
  /** View and Text only: native posts `context_menu` events to this node. */
  context_menu?: boolean;
  /** `"keyboard"`: focusable, but not by a press (HUE-1). */
  focusable?: boolean | "keyboard";
  hidden?: boolean;
  scroll?: Scroll;
  list?: ListConfig;
  accessibility?: Accessibility;
  /** View-only; the View must be a direct child of a root. */
  layer?: Layer;
  /** View-only split container declaration. */
  split?: Split;
  /** View-only pane declaration, inert unless the parent declares `split`. */
  split_pane?: SplitPane;
  outline_row?: OutlineRow;
  /** View-only table container; its direct children must form a header and a body. */
  table?: Table;
  /** View-only body cell, inert unless the View is a child of a table body row. */
  table_cell?: TableCell;
  /** View-only native chevron mark (v50). */
  chevron?: Chevron;
  /**
   * View-only focus-group entry (v52): the direct child, by position, where Tab and
   * Shift+Tab enter the group this View declares. Inert without `focus_group`.
   */
  focus_entry?: number;
  /** View-only toolbar overflow role (v58); a role but `bar` is inert outside a bar. */
  toolbar?: Toolbar;
  /**
   * View-only: native keeps the View at its end while its content or viewport changes
   * (v69). Inert unless `scroll` names exactly one axis.
   */
  stick_to_end?: boolean;
  /**
   * View-only: native posts `at_end_change` events to this node (v69), with or without
   * `stick_to_end`. Inert unless it has `list` or `scroll` names exactly one axis.
   */
  at_end_change?: boolean;
  /**
   * View-only: Enter that nothing with a better claim takes presses the first such View of
   * the topmost layer or window (v69, HUE-1). With only Views without `press` there, as a
   * disabled Button is, it does not press the focused node.
   */
  default_action?: boolean;
  /**
   * Native posts `layout_change` events to this node (v69). View, Text, TextInput and
   * Image only; inert on an inline Text.
   */
  layout_change?: boolean;
}
/** Text props: common fields plus selection; no View-only `scroll`, `list`, `layer`, `focus_group` or split declarations. */
export type TextNodeProps = Omit<
  Props,
  | "scroll"
  | "list"
  | "layer"
  | "focus_group"
  | "window_drag"
  | "focus_ring"
  | "drop"
  | "drop_style"
  | "split"
  | "split_pane"
  | "outline_row"
  | "table"
  | "table_cell"
  | "chevron"
  | "focus_entry"
  | "toolbar"
  | "stick_to_end"
  | "at_end_change"
  | "default_action"
> & {
  /** Selection declaration of the outer paragraph; spans store it without effect. */
  selectable?: boolean;
  number_of_lines?: number;
  ellipsize_mode?: "tail" | "middle" | "head" | "clip";
};
/**
 * Leaf props exclude View-and-Text `context_menu` and Text-only `selectable`. TextInput
 * and Image add `inactive_style` and `layout_change` back; the other leaves have neither.
 */
export type LeafNodeProps = Omit<
  TextNodeProps,
  | "context_menu"
  | "selectable"
  | "selected_style"
  | "inactive_style"
  | "layout_change"
  | "number_of_lines"
  | "ellipsize_mode"
>;
/** Presence selects creation-fixed multiline mode; omitted bounds default to 1/unbounded. */
export interface Multiline {
  enter?: "newline" | "submit";
  min_lines?: number;
  max_lines?: number;
}
/** Largest `min_lines` or `max_lines`, in visible lines; mirrors dekto-core. */
export const MAX_MULTILINE_LINES = 10_000;
/** Range-only links for a single-line editable combobox. */
export interface Combobox {
  list?: number;
  button?: number;
}

/**
 * Input leaf declaration. `value` on create makes the input controlled with
 * that initial text; later values travel only as `set_input_state` ops.
 */
export interface TextInputNodeProps extends LeafNodeProps {
  /** As `Props.inactive_style` (v53). */
  inactive_style?: Style;
  /** As `Props.layout_change` (v69). */
  layout_change?: boolean;
  default_value?: string;
  placeholder?: string;
  editable?: boolean;
  /** Hides the text (v69); never beside `multiline` or `combobox`. Absent is `false`. */
  secure?: boolean;
  /**
   * Draws the Mac's text-field frame and takes its metrics for the ones `style` leaves unset
   * (v69, HUE-1). Absent is `false`.
   */
  frame?: boolean;
  max_length_utf16?: number;
  value?: string;
  change_text?: boolean;
  submit?: boolean;
  multiline?: Multiline;
  combobox?: Combobox;
}
export type Patch<T> = "keep" | "reset" | { set: T };
export interface PropsPatch {
  wraps?: Patch<boolean>;
  date?: Patch<DateMode>;
  autorepeat?: Patch<boolean>;
  min?: Patch<number>;
  max?: Patch<number>;
  step?: Patch<number>;
  disabled?: Patch<boolean>;
  value_change?: Patch<boolean>;
  slide?: Patch<boolean>;
  track_color?: Patch<ColorValue>;
  fill_color?: Patch<ColorValue>;
  thumb_color?: Patch<ColorValue>;

  animating?: Patch<boolean>;
  source?: Patch<ImageRequest>;
  resize_mode?: Patch<ResizeMode>;
  load_start?: Patch<boolean>;
  load?: Patch<boolean>;
  error?: Patch<boolean>;
  default_value?: Patch<string | number>;
  placeholder?: Patch<string>;
  editable?: Patch<boolean>;
  secure?: Patch<boolean>;
  /** Anything but "keep" on a target that is no TextInput is an apply `kind` error (v69). */
  frame?: Patch<boolean>;
  max_length_utf16?: Patch<number>;
  value?: Patch<string | number>;
  change_text?: Patch<boolean>;
  submit?: Patch<boolean>;
  multiline?: Patch<Multiline>;
  combobox?: Patch<Combobox>;
  style?: Patch<Style>;
  hover_style?: Patch<Style>;
  focus_style?: Patch<Style>;
  pressed_style?: Patch<Style>;
  press?: Patch<boolean>;
  /** Anything but "keep" on a target other than View or Text is an apply `kind` error. */
  context_menu?: Patch<boolean>;
  /** Anything but "keep" on a target other than Text is an apply `kind` error. */
  selectable?: Patch<boolean>;
  number_of_lines?: Patch<number>;
  ellipsize_mode?: Patch<"tail" | "middle" | "head" | "clip">;
  focusable?: Patch<boolean | "keyboard">;
  hidden?: Patch<boolean>;
  /** Anything but "keep" on a Text target is an apply `kind` error. */
  scroll?: Patch<Scroll>;
  list?: Patch<ListConfig>;
  accessibility?: Patch<Accessibility>;
  /** Anything but "keep" on a non-View target is an apply `kind` error. */
  layer?: Patch<Layer>;
  focus_group?: Patch<FocusGroup>;
  window_drag?: Patch<true>;
  focus_ring?: Patch<true>;
  drop?: Patch<{ files: true }>;
  drop_style?: Patch<Style>;
  selected_style?: Patch<Style>;
  /** Anything but "keep" on a Slider, Stepper or ActivityIndicator is an apply `kind` error (v53). */
  inactive_style?: Patch<Style>;
  split?: Patch<Split>;
  split_pane?: Patch<SplitPane>;
  outline_row?: Patch<OutlineRow>;
  table?: Patch<Table>;
  table_cell?: Patch<TableCell>;
  chevron?: Patch<Chevron>;
  focus_entry?: Patch<number>;
  toolbar?: Patch<Toolbar>;
  /** Anything but "keep" on a non-View target is an apply `kind` error (v69). */
  stick_to_end?: Patch<boolean>;
  /** Anything but "keep" on a non-View target is an apply `kind` error (v69). */
  at_end_change?: Patch<boolean>;
  /** Anything but "keep" on a non-View target is an apply `kind` error (v69). */
  default_action?: Patch<boolean>;
  /** Anything but "keep" on a Slider, Stepper or ActivityIndicator is an apply `kind` error (v69). */
  layout_change?: Patch<boolean>;
}
/**
 * Where an image's bytes come from. `dropped` takes any `FileHandle`, not only a dropped
 * file's: a file picked with `Dialogs.open`, a save target written to, or an entry of a
 * listed folder.
 */
export type ImageSource =
  | { dropped: number; bundle?: never; file?: never; data?: never }
  | { bundle: string; file?: never; data?: never; dropped?: never }
  | { file: string; bundle?: never; data?: never; dropped?: never }
  | { data: string; bundle?: never; file?: never; dropped?: never };
export type ResizeMode = "contain" | "cover" | "stretch" | "center";
export interface ImageRequest {
  request: number;
  value: ImageSource;
}
export interface ImageNodeProps extends LeafNodeProps {
  /** As `Props.inactive_style` (v53). */
  inactive_style?: Style;
  /** As `Props.layout_change` (v69). */
  layout_change?: boolean;
  source: ImageRequest;
  resize_mode?: ResizeMode;
  load_start?: boolean;
  load?: boolean;
  error?: boolean;
}
export type ImageErrorCode =
  | "denied"
  | "not_found"
  | "too_large"
  | "unsupported_format"
  | "decode"
  | "resource_limit";
export interface ImageLoadEvent {
  width: number;
  height: number;
}
export interface ImageErrorEvent {
  code: ImageErrorCode;
}
export const MAX_IMAGE_PATH_BYTES = 4096;
export const MAX_IMAGE_DATA_BYTES =
  "data:image/jpeg;base64,".length + Math.ceil((8 * 1024 * 1024) / 3) * 4;
// Literals, not `32 * 1024 * 1024`: esbuild keeps an unused arithmetic initialiser
// in every app bundle but drops an unused literal.
export const MAX_BATCH_IMAGE_BYTES = 33_554_432; // 32 MiB
export const MAX_TOTAL_IMAGE_BYTES = 67_108_864; // 64 MiB
/** Native leaf; absent animating means true. Color defaults natively to gray. */
export interface ActivityIndicatorNodeProps extends LeafNodeProps {
  animating?: boolean;
}
/** Native slider; `value` fixes controlled mode, and focusable defaults true. */
export interface SliderNodeProps extends LeafNodeProps {
  value?: number;
  default_value?: number;
  min?: number;
  max?: number;
  step?: number;
  disabled?: boolean;
  value_change?: boolean;
  slide?: boolean;
  track_color?: ColorValue;
  /** Default `"accent"`. */
  fill_color?: ColorValue;
  thumb_color?: ColorValue;
}
/** Creation-fixed Gregorian date field configuration; arrows default true. */
export interface DateMode {
  arrows?: boolean;
}
/** Numeric arrows or an epoch-day date field; focusable defaults true. */
export interface StepperNodeProps extends Omit<LeafNodeProps, "press"> {
  date?: DateMode;
  min?: number;
  max?: number;
  step?: number;
  value?: number;
  default_value?: number;
  wraps?: boolean;
  autorepeat?: boolean;
  disabled?: boolean;
  value_change?: boolean;
}
export type Kind =
  | {
      stepper: StepperNodeProps;
      slider?: never;
      activity_indicator?: never;
      image?: never;
      text_input?: never;
      view?: never;
      text?: never;
      raw?: never;
    }
  | {
      stepper?: never;
      slider: SliderNodeProps;
      activity_indicator?: never;
      image?: never;
      text_input?: never;
      view?: never;
      text?: never;
      raw?: never;
    }
  | {
      stepper?: never;
      slider?: never;
      activity_indicator: ActivityIndicatorNodeProps;
      view?: never;
      text?: never;
      raw?: never;
      image?: never;
      text_input?: never;
    }
  | {
      stepper?: never;
      slider?: never;
      activity_indicator?: never;
      image: ImageNodeProps;
      view?: never;
      text?: never;
      raw?: never;
      text_input?: never;
    }
  | {
      stepper?: never;
      text_input: TextInputNodeProps;
      view?: never;
      text?: never;
      raw?: never;
      slider?: never;
      activity_indicator?: never;
      image?: never;
    }
  | {
      stepper?: never;
      view: Props;
      text?: never;
      raw?: never;
      slider?: never;
      activity_indicator?: never;
      image?: never;
      text_input?: never;
    }
  | {
      stepper?: never;
      text: TextNodeProps;
      view?: never;
      raw?: never;
      slider?: never;
      activity_indicator?: never;
      image?: never;
      text_input?: never;
    }
  | {
      stepper?: never;
      raw: string;
      view?: never;
      text?: never;
      slider?: never;
      activity_indicator?: never;
      image?: never;
      text_input?: never;
    };
/**
 * One-shot movement of a list, or of a View that scrolls exactly one axis (v69); the three
 * targets are exclusive. `animated` (v69, default false) is legal beside each of them, but
 * apply refuses a true one on a list, and an `index` on anything else.
 */
export type ScrollListOp = {
  op: "scroll_list";
  id: NodeId;
  animated?: boolean;
} & (
  | {
      index: number;
      view_position?: number;
      view_offset?: number;
      offset?: never;
      end?: never;
    }
  | {
      offset: number;
      index?: never;
      view_position?: never;
      view_offset?: never;
      end?: never;
    }
  | {
      end: true;
      index?: never;
      view_position?: never;
      view_offset?: never;
      offset?: never;
    }
);
/**
 * One-shot request to focus an element, or to blur it if it has focus when the request's
 * turn comes (v69). A target that cannot take focus is ignored, not refused.
 */
export interface FocusOp {
  op: "focus";
  id: NodeId;
  focused: boolean;
}
/** Native commands keep their fixed labels, bindings and availability. */
export type MenuRole =
  | "about"
  | "hide"
  | "hideOthers"
  | "showAll"
  | "quit"
  | "undo"
  | "redo"
  | "cut"
  | "copy"
  | "paste"
  | "selectAll"
  | "minimize"
  | "zoom"
  | "close"
  | "services";
export type MenuModifier = "cmd" | "ctrl" | "alt" | "shift";
export interface MenuShortcut {
  key: string;
  mods: MenuModifier[];
}
export type MenuItem =
  | {
      item: number;
      label: string;
      shortcut?: MenuShortcut;
      checked?: boolean;
      disabled?: boolean;
    }
  | { role: MenuRole }
  | { separator: true }
  | { label: string; items: MenuItem[] };
export type Menu =
  | { standard: "edit" | "window" }
  | { label: string; items: MenuItem[] };
export interface MenuBar {
  app_items: MenuItem[];
  menus: Menu[];
}
export interface WindowDeclaration {
  title: string;
  edited: boolean;
}
/** Most windows open at once, the main window included (v65). */
export const MAX_WINDOWS = 16;
/**
 * Largest window root ID (v65), one below the first element ID. Window roots are
 * 1..=MAX_WINDOW_ROOT, increasing over a session and never reused.
 */
export const MAX_WINDOW_ROOT = 65_535;
/** Shortest transparent titlebar, in points (v65). */
export const MIN_TRANSPARENT_TITLEBAR = 28;
/** Tallest transparent titlebar, in points (v65). */
export const MAX_TRANSPARENT_TITLEBAR = 96;
/**
 * Height of a transparent titlebar whose app gives none, in points. The wire has no
 * default: `{"transparent":{}}` is refused, so JS always sends a height.
 */
export const DEFAULT_TRANSPARENT_TITLEBAR = 52;
/** A window's titlebar (v65): the system one, or content beneath the native controls. */
export type WindowTitlebar = "standard" | { transparent: { height: number } };
/**
 * What an `open_window` window opens with (v65); nothing in it changes afterwards. Sizes
 * are content points in 0 (exclusive)..=2^24; a minimum above the initial size on its
 * axis fails apply. Absent fields take the wire defaults: no minimum, resizable,
 * closable and a standard titlebar.
 */
export interface WindowSpec {
  width: number;
  height: number;
  min_width?: number;
  min_height?: number;
  resizable?: boolean;
  closable?: boolean;
  titlebar?: WindowTitlebar;
}
/** Why native refused `open_window` or `close_window` (v65). */
export type WindowReason = "size" | "native" | "not_empty";
export type MenuBarError =
  | "count"
  | "depth"
  | "label"
  | "label_budget"
  | "shortcut"
  | "shortcut_count"
  | "duplicate_shortcut"
  | "duplicate_item";
/**
 * A status item's icon (v68): an SF Symbols name, or a PNG path in the app's assets
 * drawn as a template unless `template` is false.
 */
export type StatusIconDeclaration =
  | { symbol: string }
  | { bundle: string; template?: boolean };
/** A native status menu role (v68); neither posts to JS. */
export type StatusRole = "open" | "quit";
/** An entry of a status item's menu (v68); status menus have no shortcuts. */
export type StatusMenuEntry =
  | {
      item: number;
      label: string;
      checked?: boolean;
      disabled?: boolean;
      activates?: boolean;
    }
  | { role: StatusRole }
  | { separator: true }
  | { label: string; items: StatusMenuEntry[] };
/**
 * One menu-bar status item (v68). It needs an `icon` or a `title`; an absent or empty
 * `menu` means no menu.
 */
export interface StatusItemDeclaration {
  icon?: StatusIconDeclaration;
  title?: string;
  tooltip?: string;
  label?: string;
  menu?: StatusMenuEntry[];
}
/** Why native refused a `status_items` declaration (v68). */
export type StatusItemsError =
  | "count"
  | "depth"
  | "label"
  | "label_budget"
  | "text"
  | "symbol"
  | "path"
  | "content"
  | "duplicate_item";

export type Op =
  | SetSplitPaneOp
  | {
      op: "set_list_selection";
      id: NodeId;
      expected_revision: number;
      ranges: SelectionRange[];
      anchor?: number;
      cursor?: number;
    }
  | { op: "menu_bar"; root: NodeId; menu: MenuBar | null }
  | { op: "status_items"; root: NodeId; items: StatusItemDeclaration[] }
  | { op: "open_window"; root: NodeId; window: WindowSpec }
  | { op: "close_window"; root: NodeId }
  | ({ op: "window"; root: NodeId } & (
      | WindowDeclaration
      | { title: null; edited: boolean }
    ))
  | ScrollListOp
  | FocusOp
  | {
      op: "list_rows";
      id: NodeId;
      revision: number;
      count: number;
      mounted: ListRun[];
      splices?: ListSplice[];
    }
  | { op: "create"; id: NodeId; kind: Kind }
  | { op: "patch"; id: NodeId; props: PropsPatch }
  | { op: "text"; id: NodeId; text: string }
  | { op: "append_text"; id: NodeId; text: string }
  | { op: "append"; parent: NodeId; child: NodeId }
  | { op: "insert"; parent: NodeId; child: NodeId; before: NodeId }
  | { op: "remove"; parent: NodeId; child: NodeId }
  | { op: "destroy"; id: NodeId }
  | {
      op: "set_stepper_value";
      id: NodeId;
      expected_revision: number;
      value: number;
    }
  | SetInputStateOp
  | {
      op: "set_slider_value";
      id: NodeId;
      expected_revision: number;
      value: number;
    };
/**
 * Conditional replacement of a controlled input's live state, applied only when the
 * input's edit revision still equals `expected_revision`. At least one of `text` and
 * `selection` is present; `selection` is in UTF-16 units of the resulting text.
 */
/** Command one pane's live size, collapsed state or both; at least one is present. */
export type SetSplitPaneOp = { op: "set_split_pane"; id: NodeId } & (
  | { size: number; collapsed?: boolean }
  | { size?: number; collapsed: boolean }
);
export type SetInputStateOp = {
  op: "set_input_state";
  id: NodeId;
  expected_revision: number;
} & (
  | { text: string; selection?: TextSelection }
  | { text?: string; selection: TextSelection }
);
export interface Batch {
  version: number;
  ops: Op[];
}
export interface Startup {
  version: number;
  roots: NodeId[];
  environment: EnvironmentSnapshot;
  /** The font families the app declares, sorted by UTF-16 code unit (bytes, for these ASCII names) and unique. */
  fonts: string[];
}
export interface Acknowledgement {
  version: number;
}
export interface Modifiers {
  control: boolean;
  alt: boolean;
  shift: boolean;
  platform: boolean;
  function: boolean;
}
export interface KeyUpEvent {
  key: string;
  modifiers: Modifiers;
}
export interface KeyEvent extends KeyUpEvent {
  repeat: boolean;
}
/** UTF-16 selection: `anchor === head` is a caret, `head < anchor` is backward. */
export interface TextSelection {
  anchor: number;
  head: number;
}
/** Ordered UTF-16 range: `start <= end`; `start === end` is empty. */
export interface TextRange {
  start: number;
  end: number;
}
/**
 * Full snapshot of a native editable field. Delivery is latest-value: snapshots of
 * one node arrive in revision order, but intermediate revisions may be skipped.
 * `composing` is the marked input-method range, or null when none is in progress.
 * `sync` is true only for a reply to `set_input_state` (acknowledgement or resync)
 * that carries no native edit JS has not already received; such a snapshot updates
 * revision bookkeeping and never calls the user's change handler.
 */
export interface ChangeTextEvent {
  text: string;
  revision: number;
  selection: TextSelection;
  composing: TextRange | null;
  sync: boolean;
}
/** Maximum rows in a native range request, excluding its optional focus pin. */
export const MAX_REQUEST_ROWS = 512;
/** Logical row request computed against the committed rows revision. */
export interface ListRangeEvent {
  revision: number;
  start: number;
  end: number;
  focus: number | null;
  drag: number | null;
}
/** File-drop payload bounds shared with native. */
export const MAX_DROP_FILES = 256;
export const MAX_DROP_NAME_BYTES = 1024;
export const MAX_DROP_PATH_BYTES = 4096;
export const MAX_DROP_BYTES = 262_144; // 256 KiB, a literal so unused apps drop it
export const MAX_DROP_HANDLES = 4096;
export interface DroppedFile {
  name: string;
  handle: number;
  path: string | null;
}
export interface DropFilesEvent {
  x: number;
  y: number;
  files: DroppedFile[];
  total: number;
}
export interface ReorderEvent {
  row: NodeId;
  from: number;
  to: number;
  input: "pointer" | "keyboard";
}
/** Mounted row declaration; one-based level 1..4096 and no expanded leaves. */
export interface OutlineRow {
  level: number;
  expandable: boolean;
  expanded: boolean;
}
/** Largest `table_cell.column`; one below the most panes a header split may have. */
export const MAX_TABLE_COLUMN = 255;
/** Table container (v39): one row-split header and one vertical fixed-extent body. */
export interface Table {
  /** Native alternating row backgrounds; default false. */
  alternating?: boolean;
}
/** Body cell (v39): the in-flow header pane ordinal `0..=MAX_TABLE_COLUMN`. */
export interface TableCell {
  column: number;
}
/**
 * Native chevron mark (v50): `down` (the default) is NSComboBox's 7.5 x 4.5 pt
 * chevron, `up_down` NSPopUpButton's 7.5 x 10.5 pt pair, `double_right` (v58) two
 * right chevrons side by side, 15.5 x 14 pt, for a toolbar's overflow button, and
 * `search` (v69) NSSearchField's magnifier, 12.5 x 12.5 pt. Native draws it centred in the
 * View's content box in `color`, or in `inactive_color` (v59) while the window is not key when one is declared; auto sides take the mark's size.
 * Accessibility sees nothing of it.
 */
export interface Chevron {
  direction?: "down" | "up_down" | "double_right" | "search";
  color: ColorValue;
  inactive_color?: ColorValue;
}
/** Most children of one toolbar `bar` View, checked at batch end (v58). */
export const MAX_TOOLBAR_CHILDREN = 256;
/** Most items one `toolbar_overflow` event lists: a full bar but its overflow button. */
export const MAX_TOOLBAR_OVERFLOW_ITEMS = 255;
/**
 * Toolbar overflow role (v58), exactly one key: `bar` (a View native may hide children
 * of), `item` (leaves the bar in its turn, with a menu row; `priority` defaults to
 * `"standard"`), `space` (leaves in its turn, no menu row) or `overflow` (the bar's
 * » button, shown while an item is hidden).
 */
export type Toolbar =
  | { bar: ToolbarEmpty; item?: never; space?: never; overflow?: never }
  | {
      item: { priority?: "low" | "standard" | "high" };
      bar?: never;
      space?: never;
      overflow?: never;
    }
  | { space: ToolbarEmpty; bar?: never; item?: never; overflow?: never }
  | { overflow: ToolbarEmpty; bar?: never; item?: never; space?: never };
/** A toolbar role body that takes no field. */
export type ToolbarEmpty = Record<string, never>;
/** The bar's hidden items with a menu row, in child order (v58). */
export interface ToolbarOverflowEvent {
  items: NodeId[];
}
/** Ordered revision-bound intent; stale row spaces must be discarded. */
export interface Disclosure {
  rows_revision: number;
  index: number;
  action: "right" | "left" | "expand" | "collapse";
  recursive: boolean;
  input: "keyboard" | "pointer" | "accessibility";
}
export type Event =
  | ({ node: NodeId; kind: "disclosure"; priority: "discrete" } & Disclosure)
  | ({
      node: NodeId;
      kind: "split_change";
      priority: "continuous";
    } & SplitChange)
  | ({
      node: NodeId;
      kind: "layout_change";
      priority: "continuous";
    } & LayoutChange)
  | {
      node: NodeId;
      kind: "at_end_change";
      at_end: boolean;
      priority: "continuous";
    }
  | ({
      node: NodeId;
      kind: "selection_change";
      priority: "discrete";
    } & SelectionChange)
  | {
      node: NodeId;
      kind: "row_action";
      row: NodeId;
      index: number;
      priority: "discrete";
    }
  | ({
      node: NodeId;
      kind: "drop_files";
      priority: "discrete";
    } & DropFilesEvent)
  | ({ node: NodeId; kind: "reorder"; priority: "discrete" } & ReorderEvent)
  | ({
      node: NodeId;
      kind: "toolbar_overflow";
      priority: "discrete";
    } & ToolbarOverflowEvent)
  | { node: NodeId; kind: "menu_select"; item: number; priority: "discrete" }
  | ({
      node: NodeId;
      kind: "list_range";
      priority: "continuous";
    } & ListRangeEvent)
  | ({ node: NodeId; priority: "default"; request: number } & (
      | { kind: "image_load_start" }
      | ({ kind: "image_load" } & ImageLoadEvent)
      | ({ kind: "image_error" } & ImageErrorEvent)
    ))
  | ({ node: NodeId; priority: "discrete" } & (
      | {
          kind:
            | "press"
            | "focus"
            | "blur"
            | "submit"
            | "request_close"
            | "window_key"
            | "show"
            | "dismiss"
            | "slide_start"
            | "slide_end";
        }
      | { kind: "value_change"; value: number; revision: number; sync: boolean }
      | ({ kind: "context_menu" } & ContextMenuEvent)
      | ({ kind: "key_down" } & KeyEvent)
      | ({ kind: "key_up" } & KeyUpEvent)
      | ({ kind: "change_text" } & ChangeTextEvent)
    ));
/** Window logical point of a context-menu request; finite, magnitude at most 2^24. */
export interface ContextMenuEvent {
  x: number;
  y: number;
}
export type Reason =
  | { code: "menu_bar"; root: NodeId; reason: MenuBarError }
  | { code: "status_items"; root: NodeId; reason: StatusItemsError }
  | { code: "window_title"; root: NodeId }
  | { code: "window"; root: NodeId; reason: WindowReason }
  | { code: "version"; actual: number; expected: number }
  | {
      code: "limit";
      resource:
        | "depth"
        | "nodes"
        | "ops"
        | "text_bytes"
        | "total_text_bytes"
        | "batch_text_bytes"
        | "split_panes"
        | "toolbar_children"
        | "image_bytes"
        | "batch_image_bytes"
        | "list_metadata_entries"
        | "batch_list_metadata_entries"
        | "total_list_metadata_entries"
        | "total_image_bytes"
        | "windows";
      limit: number;
      value: number;
    }
  | { code: "revision" }
  | { code: "id"; id: NodeId; high_water?: NodeId }
  | {
      code:
        | "missing"
        | "kind"
        | "conflict"
        | "stepper_range"
        | "stepper_mode"
        | "stepper_revision"
        | "slider_range"
        | "slider_mode"
        | "slider_revision"
        | "scroll_request"
        | "list_rows"
        | "list_selection"
        | "split_range"
        | "split_request"
        | "outline_row"
        | "table"
        | "toolbar"
        | "list_metadata"
        | "input_mode"
        | "input_text"
        | "input_revision"
        | "image_request"
        | "image_source";
      id: NodeId;
    }
  | { code: "attached"; id: NodeId; parent: NodeId }
  | {
      code: "child_kind" | "cycle" | "not_child";
      parent: NodeId;
      child: NodeId;
    };
export type ApplyError =
  | { level: "batch"; reason: Reason }
  | { level: "op"; op: number; reason: Reason };

/** Maximum UTF-8 byte length of a native key name; mirrors dekto-core. */
export const MAX_KEY_BYTES = 32;
/** Maximum UTF-8 byte length of one string, including event text; mirrors dekto-core. */
export const MAX_TEXT_BYTES = 1_048_576;
/** Maximum byte length of a declared font family name; mirrors dekto-core. */
export const MAX_FONT_FAMILY_BYTES = 32;
/** Maximum font families one session declares in `Startup.fonts`; mirrors dekto-core. */
export const MAX_FONT_FAMILIES = 32;

/** Maximum logical row count, independent of mounted children. */
export const MAX_LIST_COUNT = 16_777_216; // 2^24, a literal so unused apps drop it
/** Maximum mounted ranges per list_rows declaration. */
export const MAX_LIST_RUNS = 16;
/** Maximum logical edits per list_rows declaration. */
export const MAX_LIST_SPLICES = 256;
/** Consecutive logical indices bound to core children. */
export interface ListRun {
  start: number;
  count: number;
}
/** Logical edit in ascending final coordinates. */
export interface ListSplice {
  at: number;
  remove: number;
  insert: number;
}

/** Sole-window snapshot delivered independently of node events and tree revision. */
export interface EnvironmentSnapshot {
  readonly root: NodeId;
  readonly revision: number;
  readonly titlebar: Titlebar;
  readonly locale: Locale;
  readonly color_scheme: "light" | "dark" | null;
  readonly window: Readonly<{
    width: number;
    height: number;
    scale: number;
    font_scale: 1;
  }>;
}

export const MAX_CLIPBOARD_BYTES = 1_048_576;
export const MAX_URL_BYTES = 8192;

/** Maximum disjoint canonical logical selection ranges. */
export const MAX_SELECTION_RANGES = 4096;
/** Optional list selection policy. */
export interface SelectionConfig {
  mode: "single" | "multiple";
  allow_empty?: boolean;
  highlight?: "native" | "none";
}
/** Nonempty half-open logical row range. */
export interface SelectionRange {
  start: number;
  count: number;
}
/** Latest native selection snapshot in a revisioned row space. */
export interface SelectionChange {
  revision: number;
  rows_revision: number;
  ranges: SelectionRange[];
  anchor: number | null;
  cursor: number | null;
  sync: boolean;
}

/** Most children of one split View, and most panes in one `split_change`. */
export const MAX_SPLIT_PANES = 256;
/** Largest divider thickness in points. */
export const MAX_SPLIT_THICKNESS = 64;
/** View-only split container declaration; omitted fields take native defaults. */
export interface Split {
  /** Default `"row"`: panes side by side, vertical dividers. */
  direction?: "row" | "column";
  /** Points in `0..=64`, default 1. */
  thickness?: number;
  /** Default black at 38 in Light and white at 38 in Dark. */
  divider_color?: ColorValue;
  /** Subscribe to `split_change`; default false. */
  split_change?: boolean;
  /**
   * Default `"adjacent"`: a divider drag trades size between the panes beside it.
   * `"last"` trades between the pane before the divider and the last in-flow pane.
   */
  drag?: "adjacent" | "last";
  /** Points in `0..=16777216` removed from both cross-axis ends of each painted divider; default 0. */
  divider_inset?: number;
}
/** View-only pane declaration; `max < min` is a `split_range` apply error. */
export interface SplitPane {
  min?: number;
  max?: number;
  /** Integer holding priority in `1..=999`, default 250; lower absorbs resizes first. */
  priority?: number;
  collapsible?: boolean;
  /** Initial size, applied once when the declaration first appears. */
  default_size?: number;
  default_collapsed?: boolean;
}
/** One pane of a `split_change` snapshot. */
export interface SplitPaneSnapshot {
  node: NodeId;
  size: number;
  collapsed: boolean;
}
/** Latest snapshot of every pane of a split View, in child order. */
export interface SplitChange {
  panes: SplitPaneSnapshot[];
  active: boolean;
}

/**
 * An element's border box relative to its parent's, in logical points (v69). Each number
 * is finite with magnitude at most 2^24, and neither size is negative.
 */
export interface LayoutChange {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Native titlebar metrics; each dimension is in logical points. */
export interface Titlebar {
  readonly style: "standard" | "transparent";
  readonly height: number;
  readonly leading: number;
}

/**
 * Gregorian locale data for date formatting (v45). The host delivers it frozen,
 * arrays included. Patterns use the v45 grammar: `y`, `M`/`MM`, `d`/`dd`, quoted
 * `'text'` and other literals; the long pattern may also use `MMMM`, `E`, `EEEE`.
 */
export interface Locale {
  /** BCP 47 language tag, such as `"en-US"`. */
  readonly tag: string;
  /** Numeric field order and separators, such as `"M/d/y"`. */
  readonly date_pattern: string;
  /** Spoken date, such as `"EEEE, MMMM d, y"`. */
  readonly long_date_pattern: string;
  /** First day of the week: 1 is Sunday, 7 is Saturday. */
  readonly first_weekday: number;
  /** The locale's digits for zero to nine. */
  readonly digits: readonly string[];
  /** Format-context month names, January first. */
  readonly months: readonly string[];
  /** Full standalone month names ("November"), January first. */
  readonly months_standalone: readonly string[];
  /**
   * Abbreviated standalone month names ("Nov"), January first, as a calendar
   * header shows them (v49).
   */
  readonly months_standalone_abbreviated: readonly string[];
  /** Full weekday names, Sunday first. */
  readonly weekdays: readonly string[];
  /** Narrow weekday names ("S"), Sunday first. */
  readonly weekdays_very_short: readonly string[];
  /**
   * Short standalone weekday names ("Su"), Sunday first, as a calendar's weekday
   * row shows them (v49).
   */
  readonly weekdays_standalone_short: readonly string[];
}

// Limits no shipped module imports: the dev-only validator uses these names and
// shipped comparisons keep pinned literals. They sit after every constant a bundle
// retains because esbuild merges adjacent kept `const`s into one `var`, and a
// dropped declaration between two of them splits it, costing every app bytes.
/** Largest `scroll_list` offset, in logical points (2^50); mirrors dekto-core. */
export const MAX_SCROLL_OFFSET = 1_125_899_906_842_624;
/** Largest UTF-8 byte length of a window title; mirrors dekto-core. */
export const MAX_WINDOW_TITLE_BYTES = 1024;
/** Largest UTF-8 byte length of one non-empty menu label; mirrors dekto-core. */
export const MAX_MENU_LABEL_BYTES = 256;
/** Largest combined UTF-8 byte length of every label in one menu bar. */
export const MAX_TOTAL_MENU_LABEL_BYTES = 65_536;
/** Largest number of top-level menus, standard and custom, in one menu bar. */
export const MAX_MENUS = 16;
/** Largest number of items in one menu bar, counted over every level. */
export const MAX_MENU_ITEMS = 1000;
/** Deepest item nesting: app items and a menu's items are level 1. */
export const MAX_MENU_DEPTH = 4;
/** Largest number of command shortcuts in one menu bar. */
export const MAX_MENU_SHORTCUTS = 128;
/** Most status items in one `status_items` declaration (v68). */
export const MAX_STATUS_ITEMS = 4;
/** Most status menu entries in one declaration, over every item and level (v68). */
export const MAX_STATUS_MENU_ITEMS = 256;
/** Largest combined UTF-8 byte length of a declaration's status menu labels (v68). */
export const MAX_TOTAL_STATUS_LABEL_BYTES = 32_768;
/** Largest UTF-8 byte length of a status item's title (v68). */
export const MAX_STATUS_TITLE_BYTES = 64;
/** Largest UTF-8 byte length of a status item's tooltip or label (v68). */
export const MAX_STATUS_TEXT_BYTES = 256;
/** Largest byte length of a status item's SF Symbols name (v68). */
export const MAX_STATUS_SYMBOL_BYTES = 64;
/** Largest UTF-8 byte length of a status item's bundle icon path (v68). */
export const MAX_STATUS_ICON_PATH_BYTES = 1024;
/** Largest Text `number_of_lines`; mirrors dekto-core. */
export const MAX_NUMBER_OF_LINES = 65_535;
