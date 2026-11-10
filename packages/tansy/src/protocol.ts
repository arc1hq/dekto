/** Every wire change requires a matching native version. */
export const PROTOCOL_VERSION = 6 as const;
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
 * `hover_style` while hovered, then `pressed_style` while pressed, each field
 * overriding the one before; native evaluates both states, JS is never told.
 */
export interface Props {
  style?: Style;
  hover_style?: Style;
  pressed_style?: Style;
  press?: boolean;
  hidden?: boolean;
  scroll?: Scroll;
}
/** Text props: the View shape without `scroll`. */
export type TextNodeProps = Omit<Props, "scroll">;
export type Patch<T> = "keep" | "reset" | { set: T };
export interface PropsPatch {
  style?: Patch<Style>;
  hover_style?: Patch<Style>;
  pressed_style?: Patch<Style>;
  press?: Patch<boolean>;
  hidden?: Patch<boolean>;
  /** Anything but "keep" on a Text target is an apply `kind` error. */
  scroll?: Patch<Scroll>;
}
export type Kind =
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
export interface Event {
  node: NodeId;
  kind: "press";
  priority: "discrete";
}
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
  | { code: "missing" | "kind"; id: NodeId }
  | { code: "attached"; id: NodeId; parent: NodeId }
  | {
      code: "child_kind" | "cycle" | "not_child";
      parent: NodeId;
      child: NodeId;
    };
export type ApplyError =
  | { level: "batch"; reason: Reason }
  | { level: "op"; op: number; reason: Reason };
