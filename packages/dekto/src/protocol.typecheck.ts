import type {
  FocusGroup,
  Kind,
  Length,
  Op,
  Props,
  PropsPatch,
  Style,
  TextNodeProps,
  Toolbar,
} from "./protocol.js";

type Reject<T extends false> = T;
// These constraints make weakened discriminants fail the package's type check.
export type ContractTypeChecks = [
  Reject<"focus_group" extends keyof TextNodeProps ? true : false>,
  Reject<"split" extends keyof TextNodeProps ? true : false>,
  Reject<"split_pane" extends keyof TextNodeProps ? true : false>,
  Reject<{ op: "set_split_pane"; id: number } extends Op ? true : false>,
  Reject<
    "focusGroup" extends keyof import("./components.js").TextProps
      ? true
      : false
  >,
  Reject<"focus_entry" extends keyof TextNodeProps ? true : false>,
  // A toolbar role (v58) names exactly one role, and only `item` takes a field.
  Reject<"toolbar" extends keyof TextNodeProps ? true : false>,
  Reject<
    { bar: Record<string, never>; item: Record<string, never> } extends Toolbar
      ? true
      : false
  >,
  Reject<{ bar: { priority: "low" } } extends Toolbar ? true : false>,
  Reject<{ item: { priority: "normal" } } extends Toolbar ? true : false>,
  Assert<{ item: { priority: "high" } } extends Toolbar ? true : false>,
  Assert<{ space: Record<string, never> } extends Toolbar ? true : false>,
  Reject<
    "focusEntry" extends keyof import("./components.js").TextProps
      ? true
      : false
  >,
  // A grid (v47) is `both`-only at the wire and View prop types.
  Reject<
    { orientation: "horizontal"; columns: 7 } extends FocusGroup ? true : false
  >,
  Reject<
    { orientation: "vertical"; columns: 7 } extends FocusGroup ? true : false
  >,
  Reject<
    { orientation: "vertical"; columns: 7 } extends NonNullable<
      import("./components.js").ViewProps["focusGroup"]
    >
      ? true
      : false
  >,
  Assert<{ columns: 7 } extends FocusGroup ? true : false>,
  Assert<{ orientation: "both"; columns: 7 } extends FocusGroup ? true : false>,
  Reject<{ op: "scroll_list"; id: number } extends Op ? true : false>,
  Reject<
    { op: "scroll_list"; id: number; end: false } extends Op ? true : false
  >,
  Reject<
    { op: "scroll_list"; id: number; index: number; offset: number } extends Op
      ? true
      : false
  >,
  Reject<
    {
      op: "scroll_list";
      id: number;
      offset: number;
      view_position: number;
    } extends Op
      ? true
      : false
  >,
  Reject<
    { op: "set_slider_value"; id: number; expected_revision: number } extends Op
      ? true
      : false
  >,
  Reject<
    {
      op: "set_slider_value";
      id: number;
      expected_revision: string;
      value: number;
    } extends Op
      ? true
      : false
  >,
  Reject<
    {
      op: "set_slider_value";
      id: number;
      expected_revision: number;
      value: string;
    } extends Op
      ? true
      : false
  >,
  Reject<{ slider: { value: string } } extends Kind ? true : false>,
  Reject<{ op: "append"; id: number } extends Op ? true : false>,
  Reject<
    { op: "create"; id: number; kind: { raw: string; view: Props } } extends Op
      ? true
      : false
  >,
  Reject<{ view: Props; raw: string } extends Kind ? true : false>,
  Reject<{ points: number; percent: number } extends Length ? true : false>,
  Reject<{ hidden: undefined } extends Props ? true : false>,
  Reject<{ hidden: { set: number } } extends PropsPatch ? true : false>,
  Reject<{ style: null } extends PropsPatch ? true : false>,
  Reject<{ style: undefined } extends PropsPatch ? true : false>,
  Reject<{ style: undefined } extends Props ? true : false>,
  Reject<{ op: "text"; id: number; text: number } extends Op ? true : false>,
  Reject<{ text: { scroll: "none" } } extends Kind ? true : false>,
  Reject<{ scroll: "vertical" } extends TextNodeProps ? true : false>,
  Reject<{ scroll: "diagonal" } extends Props ? true : false>,
  Reject<{ scroll: { set: "up" } } extends PropsPatch ? true : false>,
  Reject<{ overflow: "scroll" } extends Style ? true : false>,
  Reject<{ cursor: "hand" } extends Style ? true : false>,
  Reject<{ position: "fixed" } extends Style ? true : false>,
  Reject<{ inset: ["auto", "auto", "auto"] } extends Style ? true : false>,
  Reject<{ inset: [0, 0, 0, 0] } extends Style ? true : false>,
  Reject<
    {
      inset: [{ points: 1; percent: 1 }, "auto", "auto", "auto"];
    } extends Style
      ? true
      : false
  >,
  Reject<{ hover_style: null } extends Props ? true : false>,
  Reject<
    { pressed_style: { cursor: "grab" } } extends TextNodeProps ? true : false
  >,
  Reject<{ hover_style: { set: null } } extends PropsPatch ? true : false>,
  // `inactive_style` (v53) is on View, Text, TextInput and Image only.
  Reject<{ inactive_style: null } extends Props ? true : false>,
  Reject<
    "inactive_style" extends keyof import("./protocol.js").SliderNodeProps
      ? true
      : false
  >,
  Reject<
    "inactive_style" extends keyof import("./protocol.js").StepperNodeProps
      ? true
      : false
  >,
  Reject<
    "inactive_style" extends keyof import("./protocol.js").ActivityIndicatorNodeProps
      ? true
      : false
  >,
  Reject<{ accessibility: null } extends Props ? true : false>,
  Reject<{ accessibility: { role: "slider" } } extends Props ? true : false>,
  Reject<
    { accessibility: { state: { checked: "true" } } } extends TextNodeProps
      ? true
      : false
  >,
  Reject<{ accessibility: { label: 1 } } extends Props ? true : false>,
  Reject<{ accessibility: { tooltip: 1 } } extends Props ? true : false>,
  Assert<
    { accessibility: { value: { text: "M" } } } extends Props ? true : false
  >,
  Assert<{ accessibility: { role: "combobox" } } extends Props ? true : false>,
  Reject<{ accessibility: { value: "M" } } extends Props ? true : false>,
  Reject<{ accessibility: { value: null } } extends Props ? true : false>,
  Reject<
    { accessibility: { value: { text: 1 } } } extends Props ? true : false
  >,
  Reject<{ accessibility: { role: "comboBox" } } extends Props ? true : false>,
  Reject<{ accessibility: { set: null } } extends PropsPatch ? true : false>,
];

import type { z } from "zod";
import type * as Wire from "./protocol.js";
import type * as Schema from "./protocol.schema.js";

// Zod models absent optional keys as undefined. Strip only optional-key
// undefined recursively; required fields retain their full inferred types.
type Exact<T> = T extends readonly unknown[]
  ? { [K in keyof T]: Exact<T[K]> }
  : T extends object
    ? {
        [K in keyof T]: Exact<
          Record<never, never> extends Pick<T, K>
            ? Exclude<T[K], undefined>
            : T[K]
        >;
      }
    : T;
type Assert<T extends true> = T;
export type SchemaAgreement = [
  Assert<
    [Wire.Split] extends [Exact<z.infer<typeof Schema.split>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.split>>] extends [Wire.Split] ? true : false
  >,
  Assert<
    [Wire.SplitPane] extends [Exact<z.infer<typeof Schema.splitPane>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.splitPane>>] extends [Wire.SplitPane]
      ? true
      : false
  >,
  // The chevron's field types (v50; `inactive_color` since v59). An optional key one side
  // lacks still passes; the shared fixture's decode outcomes catch that.
  Assert<
    [Wire.Chevron] extends [Exact<z.infer<typeof Schema.chevron>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.chevron>>] extends [Wire.Chevron]
      ? true
      : false
  >,
  Assert<
    [Wire.NodeId] extends [Exact<z.infer<typeof Schema.id>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.id>>] extends [Wire.NodeId] ? true : false
  >,
  Assert<
    [Wire.Direction] extends [Exact<z.infer<typeof Schema.direction>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.direction>>] extends [Wire.Direction]
      ? true
      : false
  >,
  Assert<
    [Wire.Justify] extends [Exact<z.infer<typeof Schema.justify>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.justify>>] extends [Wire.Justify]
      ? true
      : false
  >,
  Assert<
    [Wire.Align] extends [Exact<z.infer<typeof Schema.align>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.align>>] extends [Wire.Align] ? true : false
  >,
  Assert<
    [Wire.TextAlign] extends [Exact<z.infer<typeof Schema.textAlign>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.textAlign>>] extends [Wire.TextAlign]
      ? true
      : false
  >,
  Assert<
    [Wire.FontWeight] extends [Exact<z.infer<typeof Schema.fontWeight>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontWeight>>] extends [Wire.FontWeight]
      ? true
      : false
  >,
  Assert<
    [Wire.FlexWrap] extends [Exact<z.infer<typeof Schema.flexWrap>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.flexWrap>>] extends [Wire.FlexWrap]
      ? true
      : false
  >,
  Assert<
    [Wire.AlignContent] extends [Exact<z.infer<typeof Schema.alignContent>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.alignContent>>] extends [Wire.AlignContent]
      ? true
      : false
  >,
  Assert<
    [Wire.AlignSelf] extends [Exact<z.infer<typeof Schema.alignSelf>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.alignSelf>>] extends [Wire.AlignSelf]
      ? true
      : false
  >,
  Assert<
    [Wire.FontFamily] extends [Exact<z.infer<typeof Schema.fontFamily>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontFamily>>] extends [Wire.FontFamily]
      ? true
      : false
  >,
  Assert<
    [Wire.FontStyle] extends [Exact<z.infer<typeof Schema.fontStyle>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontStyle>>] extends [Wire.FontStyle]
      ? true
      : false
  >,
  Assert<
    [Wire.FontNumericSpacing] extends [
      Exact<z.infer<typeof Schema.fontNumericSpacing>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontNumericSpacing>>] extends [
      Wire.FontNumericSpacing,
    ]
      ? true
      : false
  >,
  Assert<
    [Wire.TextDecorationLine] extends [
      Exact<z.infer<typeof Schema.textDecorationLine>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.textDecorationLine>>] extends [
      Wire.TextDecorationLine,
    ]
      ? true
      : false
  >,
  Assert<
    [Wire.Length] extends [Exact<z.infer<typeof Schema.length>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.length>>] extends [Wire.Length] ? true : false
  >,
  Assert<
    [Wire.Color] extends [Exact<z.infer<typeof Schema.color>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.color>>] extends [Wire.Color] ? true : false
  >,
  Assert<
    [Wire.Edges] extends [Exact<z.infer<typeof Schema.edgesSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.edgesSchema>>] extends [Wire.Edges]
      ? true
      : false
  >,
  Assert<
    [Wire.Margin] extends [Exact<z.infer<typeof Schema.marginSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.marginSchema>>] extends [Wire.Margin]
      ? true
      : false
  >,
  Assert<
    [Wire.Style] extends [Exact<z.infer<typeof Schema.styleSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.styleSchema>>] extends [Wire.Style]
      ? true
      : false
  >,
  Assert<
    [Wire.Accessibility] extends [Exact<z.infer<typeof Schema.accessibility>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.accessibility>>] extends [Wire.Accessibility]
      ? true
      : false
  >,
  Assert<
    [Wire.AccessibilityRole] extends [
      Exact<z.infer<typeof Schema.accessibilityRole>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.accessibilityRole>>] extends [
      Wire.AccessibilityRole,
    ]
      ? true
      : false
  >,
  Assert<
    [Wire.Props] extends [Exact<z.infer<typeof Schema.props>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.props>>] extends [Wire.Props] ? true : false
  >,
  Assert<
    [Wire.TextNodeProps] extends [Exact<z.infer<typeof Schema.textProps>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.textProps>>] extends [Wire.TextNodeProps]
      ? true
      : false
  >,
  Assert<
    [Wire.Overflow] extends [Exact<z.infer<typeof Schema.overflow>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.overflow>>] extends [Wire.Overflow]
      ? true
      : false
  >,
  Assert<
    [Wire.Scroll] extends [Exact<z.infer<typeof Schema.scroll>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.scroll>>] extends [Wire.Scroll] ? true : false
  >,
  Assert<
    [Wire.Cursor] extends [Exact<z.infer<typeof Schema.cursor>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.cursor>>] extends [Wire.Cursor] ? true : false
  >,
  Assert<
    [Wire.PropsPatch] extends [Exact<z.infer<typeof Schema.propsPatch>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.propsPatch>>] extends [Wire.PropsPatch]
      ? true
      : false
  >,
  Assert<
    [Wire.Kind] extends [Exact<z.infer<typeof Schema.kind>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.kind>>] extends [Wire.Kind] ? true : false
  >,
  Assert<[Wire.Op] extends [Exact<z.infer<typeof Schema.op>>] ? true : false>,
  Assert<[Exact<z.infer<typeof Schema.op>>] extends [Wire.Op] ? true : false>,
  Assert<
    [Wire.Batch] extends [Exact<z.infer<typeof Schema.batchSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.batchSchema>>] extends [Wire.Batch]
      ? true
      : false
  >,
  Assert<
    [Wire.Event] extends [Exact<z.infer<typeof Schema.eventSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.eventSchema>>] extends [Wire.Event]
      ? true
      : false
  >,
  Assert<
    [Wire.Startup] extends [Exact<z.infer<typeof Schema.startupSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.startupSchema>>] extends [Wire.Startup]
      ? true
      : false
  >,
  Assert<
    [Wire.Acknowledgement] extends [
      Exact<z.infer<typeof Schema.acknowledgementSchema>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.acknowledgementSchema>>] extends [
      Wire.Acknowledgement,
    ]
      ? true
      : false
  >,
  Assert<
    [Wire.Reason] extends [Exact<z.infer<typeof Schema.reasonSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.reasonSchema>>] extends [Wire.Reason]
      ? true
      : false
  >,
  Assert<
    [Wire.ApplyError] extends [Exact<z.infer<typeof Schema.applyErrorSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.applyErrorSchema>>] extends [Wire.ApplyError]
      ? true
      : false
  >,
  Assert<
    [Wire.Patch<string>] extends [Exact<z.infer<typeof Schema.patchSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.patchSchema>>] extends [Wire.Patch<string>]
      ? true
      : false
  >,
];

// These constraints guard public focus props and callback payloads independently of the wire mirror.
export type FocusTypeChecks = [
  Reject<{ focusable: number } extends Props ? true : false>,
  Reject<{ focus_style: null } extends Props ? true : false>,
  Reject<{ focus_style: { set: null } } extends PropsPatch ? true : false>,
  Reject<
    "repeat" extends keyof import("./protocol.js").KeyUpEvent ? true : false
  >,
  Assert<
    {
      focusable: false;
      focusStyle: { paddingTop: number };
      onKeyDown: (event: import("./protocol.js").KeyEvent) => void;
    } extends import("./components.js").PressableProps
      ? true
      : false
  >,
  Assert<
    {
      onFocus: () => void;
      onBlur: () => void;
      onKeyUp: (event: import("./protocol.js").KeyUpEvent) => void;
    } extends import("./components.js").TextProps
      ? true
      : false
  >,
];

import { createElement } from "react";
import { List, type ListProps } from "./list.js";

const typedRows: ListProps<{ id: string }> = {
  data: [{ id: "row" }],
  itemExtent: 40,
  keyExtractor: (item, index) => `${item.id}-${index}`,
  renderItem: ({ item, index }) => `${item.id}-${index}`,
};
void List(typedRows);
createElement(List<{ id: string }>, typedRows);
export type ListTypeChecks = [
  Reject<
    {
      data: readonly number[];
      itemExtent: number;
      keyExtractor: (item: string) => string;
      renderItem: () => null;
    } extends ListProps<number>
      ? true
      : false
  >,
  Reject<{ list: Wire.ListConfig } extends TextNodeProps ? true : false>,
];

/** Image source and declaration mirrors must agree in both directions. */
export type ImageTypeChecks = [
  Assert<
    [Wire.ImageSource] extends [Exact<z.infer<typeof Schema.imageSource>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.imageSource>>] extends [Wire.ImageSource]
      ? true
      : false
  >,
  Assert<
    [Wire.ImageNodeProps] extends [Exact<z.infer<typeof Schema.imageProps>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.imageProps>>] extends [Wire.ImageNodeProps]
      ? true
      : false
  >,
];

type SchemaOp = Exact<z.infer<typeof Schema.op>>;
type SchemaEvent = Exact<z.infer<typeof Schema.eventSchema>>;
/** The controlled-input op and `change_text` reply flag agree with the schema. */
export type ControlledInputTypeChecks = [
  Assert<
    [Wire.SetInputStateOp] extends [
      Extract<SchemaOp, { op: "set_input_state" }>,
    ]
      ? true
      : false
  >,
  Assert<
    [Wire.ChangeTextEvent] extends [
      Omit<
        Extract<SchemaEvent, { kind: "change_text" }>,
        "node" | "kind" | "priority"
      >,
    ]
      ? true
      : false
  >,
  Assert<
    [
      Omit<
        Extract<SchemaEvent, { kind: "change_text" }>,
        "node" | "kind" | "priority"
      >,
    ] extends [Wire.ChangeTextEvent]
      ? true
      : false
  >,
  Reject<
    { op: "set_input_state"; id: number; expected_revision: number } extends Op
      ? true
      : false
  >,
  Reject<
    {
      op: "set_input_state";
      id: number;
      expected_revision: number;
      text: null;
    } extends Op
      ? true
      : false
  >,
  Reject<
    {
      text: string;
      revision: number;
      selection: Wire.TextSelection;
      composing: null;
    } extends Wire.ChangeTextEvent
      ? true
      : false
  >,
];

type CommonList = Omit<ListProps<number>, "itemExtent" | "estimatedItemExtent">;
export type EstimatedListTypeChecks = [
  Reject<
    {
      axis: "vertical";
      item_extent: number;
      estimated_item_extent: number;
    } extends Wire.ListConfig
      ? true
      : false
  >,
  Reject<{ axis: "vertical" } extends Wire.ListConfig ? true : false>,
  Reject<CommonList extends ListProps<number> ? true : false>,
  Reject<
    CommonList & {
      itemExtent: number;
      estimatedItemExtent: number;
    } extends ListProps<number>
      ? true
      : false
  >,
  Reject<
    CommonList & {
      itemExtent: undefined;
      estimatedItemExtent: number;
    } extends ListProps<number>
      ? true
      : false
  >,
];
const measuredRows: ListProps<{ id: string }> = {
  data: typedRows.data,
  estimatedItemExtent: 56,
  keyExtractor: typedRows.keyExtractor,
  renderItem: typedRows.renderItem,
};
void List(measuredRows);

/** Windowed lists retain one canonical true-or-absent flag. */
export type WindowedChecks = [
  Assert<
    {
      axis: "vertical";
      item_extent: number;
      windowed: true;
    } extends Wire.ListConfig
      ? true
      : false
  >,
  Reject<
    {
      axis: "vertical";
      item_extent: number;
      windowed: false;
    } extends Wire.ListConfig
      ? true
      : false
  >,
];

/** Range payload and continuous priority agree in both event mirrors. */
export type ListRangeTypeChecks = [
  Assert<
    Extract<Wire.Event, { kind: "list_range" }> extends Extract<
      SchemaEvent,
      { kind: "list_range" }
    >
      ? true
      : false
  >,
  Assert<
    Extract<SchemaEvent, { kind: "list_range" }> extends Extract<
      Wire.Event,
      { kind: "list_range" }
    >
      ? true
      : false
  >,
];

/** The layer declaration agrees with the schema and stays View-only. */
export type LayerTypeChecks = [
  Assert<
    [Wire.Layer] extends [Exact<z.infer<typeof Schema.layer>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.layer>>] extends [Wire.Layer] ? true : false
  >,
  Assert<{ sheet: Record<never, never> } extends Wire.Layer ? true : false>,
  Assert<{ sheet: { open: false } } extends Wire.Layer ? true : false>,
  Reject<{ sheet: null } extends Wire.Layer ? true : false>,
  Reject<{ sheet: { open: null } } extends Wire.Layer ? true : false>,
  Reject<{ sheet: { open: string } } extends Wire.Layer ? true : false>,
  Reject<{ sheet: { open: undefined } } extends Wire.Layer ? true : false>,
  Assert<{ modal: Record<never, never> } extends Wire.Layer ? true : false>,
  Assert<
    { popover: { anchor: { node: number } } } extends Wire.Layer ? true : false
  >,
  Reject<{ popover: Record<never, never> } extends Wire.Layer ? true : false>,
  Reject<{ popover: { anchor: null } } extends Wire.Layer ? true : false>,
  Assert<
    {
      popover: { anchor: { node: number }; initial_focus: "checked" };
    } extends Wire.Layer
      ? true
      : false
  >,
  Reject<
    {
      popover: { anchor: { node: number }; initial_focus: "selected" };
    } extends Wire.Layer
      ? true
      : false
  >,
  Reject<
    { popover: { anchor: { node: number }; side: "up" } } extends Wire.Layer
      ? true
      : false
  >,
  Reject<
    {
      popover: { anchor: { node: number }; offset: undefined };
    } extends Wire.Layer
      ? true
      : false
  >,
  Reject<Record<never, never> extends Wire.Layer ? true : false>,
  Reject<{ modal: null } extends Wire.Layer ? true : false>,
  Reject<{ modal: { animation: "spin" } } extends Wire.Layer ? true : false>,
  Reject<{ modal: { open: "yes" } } extends Wire.Layer ? true : false>,
  Reject<{ modal: { open: undefined } } extends Wire.Layer ? true : false>,
  Reject<{ layer: null } extends Wire.Props ? true : false>,
  Reject<{ layer: Wire.Layer } extends TextNodeProps ? true : false>,
  Reject<{ layer: Wire.Layer } extends Wire.TextInputNodeProps ? true : false>,
];

/** Context-menu interest is View and Text only; its event carries a numeric point. */
export type ContextMenuTypeChecks = [
  Assert<{ context_menu: true } extends Wire.Props ? true : false>,
  Assert<{ context_menu: false } extends TextNodeProps ? true : false>,
  Assert<{ context_menu: { set: true } } extends PropsPatch ? true : false>,
  Reject<{ context_menu: undefined } extends Wire.Props ? true : false>,
  Reject<{ context_menu: "yes" } extends TextNodeProps ? true : false>,
  Reject<{ context_menu: { set: 1 } } extends PropsPatch ? true : false>,
  Reject<{ context_menu: true } extends Wire.TextInputNodeProps ? true : false>,
  Reject<{ context_menu: true } extends Wire.ImageNodeProps ? true : false>,
  Reject<
    { context_menu: true } extends Wire.ActivityIndicatorNodeProps
      ? true
      : false
  >,
  Reject<{ context_menu: true } extends Wire.SliderNodeProps ? true : false>,
  Assert<
    {
      node: number;
      kind: "context_menu";
      priority: "discrete";
      x: number;
      y: number;
    } extends Wire.Event
      ? true
      : false
  >,
  Reject<
    {
      node: number;
      kind: "context_menu";
      priority: "discrete";
      x: number;
    } extends Wire.Event
      ? true
      : false
  >,
  Reject<
    {
      node: number;
      kind: "context_menu";
      priority: "default";
      x: number;
      y: number;
    } extends Wire.Event
      ? true
      : false
  >,
  Assert<"menuitemcheckbox" extends Wire.AccessibilityRole ? true : false>,
  Assert<"menuitemradio" extends Wire.AccessibilityRole ? true : false>,
  Reject<"menuItemRadio" extends Wire.AccessibilityRole ? true : false>,
];

/** Multiline defaults and optional bounds agree with the schema. */
export type MultilineTypeChecks = [
  Assert<
    [Wire.Multiline] extends [Exact<z.infer<typeof Schema.multiline>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.multiline>>] extends [Wire.Multiline]
      ? true
      : false
  >,
  Reject<{ multiline: true } extends Wire.TextInputNodeProps ? true : false>,
  Reject<
    { multiline: undefined } extends Wire.TextInputNodeProps ? true : false
  >,
  Reject<{ enter: "other" } extends Wire.Multiline ? true : false>,
];

/** Explicit item metadata must stick; decorations never stick. */
export type RowMetadataChecks = [
  Assert<
    { index: number; kind: "header" } extends Wire.ListRowMetadata
      ? true
      : false
  >,
  Assert<
    { index: number; kind: "item"; sticky: true } extends Wire.ListRowMetadata
      ? true
      : false
  >,
  Reject<
    { index: number; kind: "item" } extends Wire.ListRowMetadata ? true : false
  >,
  Reject<
    {
      index: number;
      kind: "decoration";
      sticky: true;
    } extends Wire.ListRowMetadata
      ? true
      : false
  >,
  Reject<
    {
      index: number;
      kind: "header";
      sticky: false;
    } extends Wire.ListRowMetadata
      ? true
      : false
  >,
];

export type StepperWireTypeChecks = [
  Reject<{ stepper: { value: undefined } } extends Kind ? true : false>,
  Reject<{ stepper: { wraps: undefined } } extends Kind ? true : false>,
  Reject<{ stepper: { step: string } } extends Kind ? true : false>,
  Reject<
    "press" extends keyof import("./protocol.js").StepperNodeProps
      ? true
      : false
  >,
  Reject<
    "children" extends keyof import("./protocol.js").StepperNodeProps
      ? true
      : false
  >,
  Reject<
    { stepper: { min: number }; slider: { min: number } } extends Kind
      ? true
      : false
  >,
  Reject<
    { op: "set_stepper_value"; id: number; value: number } extends Op
      ? true
      : false
  >,
  Reject<
    {
      op: "set_stepper_value";
      id: number;
      expected_revision: number;
      value: string;
    } extends Op
      ? true
      : false
  >,
];
