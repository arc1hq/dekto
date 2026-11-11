/** Every wire change requires a matching native version. */
export const PROTOCOL_VERSION = 10 as const;
export type NodeId = number;
export type Direction = "row" | "column";
export type Justify =
  | "start"
  | "center"
  | "end"
  | "space_between"
  | "space_around"
  | "space_evenly";
export type Align = "start" | "center" | "end" | "stretch";
export type TextAlign = "start" | "center" | "end";
export type FontWeight = "normal" | "medium" | "bold";
export type Overflow = "visible" | "hidden";
/** Pointer cursor over a node and its descendants, innermost first. */
export type Cursor = "default" | "pointer" | "text";
/** Scroll axes of a View; the offset is native state, never a prop. */
export type Scroll = "none" | "vertical" | "horizontal" | "both";
/** Fixed-extent native list declaration. */
export interface ListConfig {
  axis: "vertical" | "horizontal";
  item_extent: number;
  overscan?: number;
}
export type Length =
  | "auto"
  | { points: number; percent?: never }
  | { percent: number; points?: never };
export type Color = [number, number, number, number];
export type Edges = [number, number, number, number];
/** Optional keys may be omitted; the decoder rejects explicit undefined. */
export interface Style {
  direction?: Direction;
  justify?: Justify;
  align?: Align;
  gap?: number;
  padding?: Edges;
  margin?: Edges;
  width?: Length;
  height?: Length;
  min_width?: Length;
  min_height?: Length;
  max_width?: Length;
  max_height?: Length;
  grow?: number;
  shrink?: number;
  basis?: Length;
  background?: Color;
  border_width?: number;
  border_color?: Color;
  border_radius?: number;
  opacity?: number;
  color?: Color;
  font_size?: number;
  font_weight?: FontWeight;
  line_height?: number;
  text_align?: TextAlign;
  overflow?: Overflow;
  cursor?: Cursor;
}
/**
 * View props. `scroll` is View-only. The effective style is `style`, then
 * `focus_style` while focus-visible, then `hover_style` while hovered, then `pressed_style` while pressed, each field
 * overriding the one before; native evaluates both states, JS is never told.
 */
export interface Props {
  style?: Style;
  hover_style?: Style;
  focus_style?: Style;
  pressed_style?: Style;
  press?: boolean;
  focusable?: boolean;
  hidden?: boolean;
  scroll?: Scroll;
  list?: ListConfig;
}
/** Text props: the View shape without `scroll`. */
export type TextNodeProps = Omit<Props, "scroll" | "list">;
/** Uncontrolled single-line leaf declaration; controlled value is reserved. */
export interface TextInputNodeProps extends TextNodeProps {
  default_value?: string;
  placeholder?: string;
  editable?: boolean;
  max_length_utf16?: number;
  value?: string;
  change_text?: boolean;
  submit?: boolean;
}
export type Patch<T> = "keep" | "reset" | { set: T };
export interface PropsPatch {
  default_value?: Patch<string>;
  placeholder?: Patch<string>;
  editable?: Patch<boolean>;
  max_length_utf16?: Patch<number>;
  value?: Patch<string>;
  change_text?: Patch<boolean>;
  submit?: Patch<boolean>;
  style?: Patch<Style>;
  hover_style?: Patch<Style>;
  focus_style?: Patch<Style>;
  pressed_style?: Patch<Style>;
  press?: Patch<boolean>;
  focusable?: Patch<boolean>;
  hidden?: Patch<boolean>;
  /** Anything but "keep" on a Text target is an apply `kind` error. */
  scroll?: Patch<Scroll>;
  list?: Patch<ListConfig>;
}
export type Kind =
  | { text_input: TextInputNodeProps; view?: never; text?: never; raw?: never }
  | { view: Props; text?: never; raw?: never }
  | { text: TextNodeProps; view?: never; raw?: never }
  | { raw: string; view?: never; text?: never };
export type Op =
  | { op: "create"; id: NodeId; kind: Kind }
  | { op: "patch"; id: NodeId; props: PropsPatch }
  | { op: "text"; id: NodeId; text: string }
  | { op: "append"; parent: NodeId; child: NodeId }
  | { op: "insert"; parent: NodeId; child: NodeId; before: NodeId }
  | { op: "remove"; parent: NodeId; child: NodeId }
  | { op: "destroy"; id: NodeId };
export interface Batch {
  version: number;
  ops: Op[];
}
export interface Startup {
  version: number;
  roots: NodeId[];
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
 */
export interface ChangeTextEvent {
  text: string;
  revision: number;
  selection: TextSelection;
  composing: TextRange | null;
}
export type Event = { node: NodeId; priority: "discrete" } & (
  | { kind: "press" | "focus" | "blur" | "submit" }
  | ({ kind: "key_down" } & KeyEvent)
  | ({ kind: "key_up" } & KeyUpEvent)
  | ({ kind: "change_text" } & ChangeTextEvent)
);
export type Reason =
  | { code: "version"; actual: number; expected: number }
  | {
      code: "limit";
      resource:
        | "depth"
        | "nodes"
        | "ops"
        | "text_bytes"
        | "total_text_bytes"
        | "batch_text_bytes";
      limit: number;
      value: number;
    }
  | { code: "revision" }
  | { code: "id"; id: NodeId; high_water?: NodeId }
  | {
      code: "missing" | "kind" | "conflict" | "input_mode" | "input_text";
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

/** Maximum UTF-8 byte length of a native key name; mirrors tansy-core. */
export const MAX_KEY_BYTES = 32;
/** Maximum UTF-8 byte length of one string, including event text; mirrors tansy-core. */
export const MAX_TEXT_BYTES = 1_048_576;
