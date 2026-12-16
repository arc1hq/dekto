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
  Reject<{ op: "append_text"; id: number } extends Op ? true : false>,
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

// Both sides of every comparison go through Exact, recursively. Zod models an absent
// optional key as undefined, so an optional key drops undefined; and it becomes a
// required key that may hold `Absent`, so an optional key one side lacks fails the
// mutual `extends` instead of passing. An optional key of type never (`percent?: never`,
// which keeps a union's arms apart) is the key's absence, so it is dropped. Required
// fields keep their full types.
declare const absent: unique symbol;
type Absent = typeof absent;
type Optional<T, K extends keyof T> =
  Record<never, never> extends Pick<T, K> ? true : false;
type Exact<T> = T extends readonly unknown[]
  ? { [K in keyof T]: Exact<T[K]> }
  : T extends object
    ? {
        [K in keyof T as Optional<T, K> extends true
          ? [Exclude<T[K], undefined>] extends [never]
            ? never
            : K
          : K]-?: Optional<T, K> extends true
          ? Exact<Exclude<T[K], undefined>> | Absent
          : Exact<T[K]>;
      }
    : T;
type Assert<T extends true> = T;
/** Exact itself: a key one side lacks fails; zod's undefined and a never key do not. */
export type ExactChecks = [
  Reject<[Exact<{ a: 1 }>] extends [Exact<{ a: 1; b?: 2 }>] ? true : false>,
  Reject<
    [Exact<{ a: { b: 1 } }>] extends [Exact<{ a: { b: 1; c?: 2 } }>]
      ? true
      : false
  >,
  Reject<[Exact<{ a?: 1 }>] extends [Exact<{ a: 1 }>] ? true : false>,
  Assert<
    [Exact<{ a?: 1 | undefined }>] extends [Exact<{ a?: 1 }>] ? true : false
  >,
  Assert<
    [Exact<{ a?: 1 }>] extends [Exact<{ a?: 1 | undefined }>] ? true : false
  >,
  Assert<[Exact<{ a: 1 }>] extends [Exact<{ a: 1; b?: never }>] ? true : false>,
];
export type SchemaAgreement = [
  Assert<
    [Exact<Wire.Split>] extends [Exact<z.infer<typeof Schema.split>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.split>>] extends [Exact<Wire.Split>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.SplitPane>] extends [Exact<z.infer<typeof Schema.splitPane>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.splitPane>>] extends [Exact<Wire.SplitPane>]
      ? true
      : false
  >,
  // The chevron's field types (v50; `inactive_color` since v59).
  Assert<
    [Exact<Wire.Chevron>] extends [Exact<z.infer<typeof Schema.chevron>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.chevron>>] extends [Exact<Wire.Chevron>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.NodeId>] extends [Exact<z.infer<typeof Schema.id>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.id>>] extends [Exact<Wire.NodeId>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Direction>] extends [Exact<z.infer<typeof Schema.direction>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.direction>>] extends [Exact<Wire.Direction>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Justify>] extends [Exact<z.infer<typeof Schema.justify>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.justify>>] extends [Exact<Wire.Justify>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Align>] extends [Exact<z.infer<typeof Schema.align>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.align>>] extends [Exact<Wire.Align>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.TextAlign>] extends [Exact<z.infer<typeof Schema.textAlign>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.textAlign>>] extends [Exact<Wire.TextAlign>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.FontWeight>] extends [Exact<z.infer<typeof Schema.fontWeight>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontWeight>>] extends [Exact<Wire.FontWeight>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.FlexWrap>] extends [Exact<z.infer<typeof Schema.flexWrap>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.flexWrap>>] extends [Exact<Wire.FlexWrap>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.AlignContent>] extends [
      Exact<z.infer<typeof Schema.alignContent>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.alignContent>>] extends [
      Exact<Wire.AlignContent>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.AlignSelf>] extends [Exact<z.infer<typeof Schema.alignSelf>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.alignSelf>>] extends [Exact<Wire.AlignSelf>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.GenericFontFamily>] extends [
      Exact<z.infer<typeof Schema.genericFontFamily>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.genericFontFamily>>] extends [
      Exact<Wire.GenericFontFamily>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.FontFamily>] extends [Exact<z.infer<typeof Schema.fontFamily>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontFamily>>] extends [Exact<Wire.FontFamily>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.FontStyle>] extends [Exact<z.infer<typeof Schema.fontStyle>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontStyle>>] extends [Exact<Wire.FontStyle>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.FontNumericSpacing>] extends [
      Exact<z.infer<typeof Schema.fontNumericSpacing>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.fontNumericSpacing>>] extends [
      Exact<Wire.FontNumericSpacing>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.TextDecorationLine>] extends [
      Exact<z.infer<typeof Schema.textDecorationLine>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.textDecorationLine>>] extends [
      Exact<Wire.TextDecorationLine>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Length>] extends [Exact<z.infer<typeof Schema.length>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.length>>] extends [Exact<Wire.Length>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Color>] extends [Exact<z.infer<typeof Schema.color>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.color>>] extends [Exact<Wire.Color>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.SystemColor>] extends [
      Exact<z.infer<typeof Schema.systemColor>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.systemColor>>] extends [
      Exact<Wire.SystemColor>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.ColorValue>] extends [Exact<z.infer<typeof Schema.colorValue>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.colorValue>>] extends [Exact<Wire.ColorValue>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Edges>] extends [Exact<z.infer<typeof Schema.edgesSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.edgesSchema>>] extends [Exact<Wire.Edges>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Margin>] extends [Exact<z.infer<typeof Schema.marginSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.marginSchema>>] extends [Exact<Wire.Margin>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Style>] extends [Exact<z.infer<typeof Schema.styleSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.styleSchema>>] extends [Exact<Wire.Style>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Accessibility>] extends [
      Exact<z.infer<typeof Schema.accessibility>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.accessibility>>] extends [
      Exact<Wire.Accessibility>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.AccessibilityRole>] extends [
      Exact<z.infer<typeof Schema.accessibilityRole>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.accessibilityRole>>] extends [
      Exact<Wire.AccessibilityRole>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Props>] extends [Exact<z.infer<typeof Schema.props>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.props>>] extends [Exact<Wire.Props>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.TextNodeProps>] extends [
      Exact<z.infer<typeof Schema.textProps>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.textProps>>] extends [
      Exact<Wire.TextNodeProps>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Overflow>] extends [Exact<z.infer<typeof Schema.overflow>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.overflow>>] extends [Exact<Wire.Overflow>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Scroll>] extends [Exact<z.infer<typeof Schema.scroll>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.scroll>>] extends [Exact<Wire.Scroll>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Cursor>] extends [Exact<z.infer<typeof Schema.cursor>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.cursor>>] extends [Exact<Wire.Cursor>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.PropsPatch>] extends [Exact<z.infer<typeof Schema.propsPatch>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.propsPatch>>] extends [Exact<Wire.PropsPatch>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Kind>] extends [Exact<z.infer<typeof Schema.kind>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.kind>>] extends [Exact<Wire.Kind>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Op>] extends [Exact<z.infer<typeof Schema.op>>] ? true : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.op>>] extends [Exact<Wire.Op>] ? true : false
  >,
  Assert<
    [Exact<Wire.Batch>] extends [Exact<z.infer<typeof Schema.batchSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.batchSchema>>] extends [Exact<Wire.Batch>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Event>] extends [Exact<z.infer<typeof Schema.eventSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.eventSchema>>] extends [Exact<Wire.Event>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Startup>] extends [Exact<z.infer<typeof Schema.startupSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.startupSchema>>] extends [Exact<Wire.Startup>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Acknowledgement>] extends [
      Exact<z.infer<typeof Schema.acknowledgementSchema>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.acknowledgementSchema>>] extends [
      Exact<Wire.Acknowledgement>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Reason>] extends [Exact<z.infer<typeof Schema.reasonSchema>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.reasonSchema>>] extends [Exact<Wire.Reason>]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.ApplyError>] extends [
      Exact<z.infer<typeof Schema.applyErrorSchema>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.applyErrorSchema>>] extends [
      Exact<Wire.ApplyError>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.Patch<string>>] extends [
      Exact<z.infer<typeof Schema.patchSchema>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.patchSchema>>] extends [
      Exact<Wire.Patch<string>>,
    ]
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
    [Exact<Wire.ImageSource>] extends [
      Exact<z.infer<typeof Schema.imageSource>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.imageSource>>] extends [
      Exact<Wire.ImageSource>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.ImageNodeProps>] extends [
      Exact<z.infer<typeof Schema.imageProps>>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.imageProps>>] extends [
      Exact<Wire.ImageNodeProps>,
    ]
      ? true
      : false
  >,
];

type SchemaOp = Exact<z.infer<typeof Schema.op>>;
type SchemaEvent = Exact<z.infer<typeof Schema.eventSchema>>;
/** The controlled-input op and `change_text` reply flag agree with the schema. */
export type ControlledInputTypeChecks = [
  Assert<
    [Exact<Wire.SetInputStateOp>] extends [
      Extract<SchemaOp, { op: "set_input_state" }>,
    ]
      ? true
      : false
  >,
  Assert<
    [Exact<Wire.ChangeTextEvent>] extends [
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
    ] extends [Exact<Wire.ChangeTextEvent>]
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
    Extract<Exact<Wire.Event>, { kind: "list_range" }> extends Extract<
      SchemaEvent,
      { kind: "list_range" }
    >
      ? true
      : false
  >,
  Assert<
    Extract<SchemaEvent, { kind: "list_range" }> extends Extract<
      Exact<Wire.Event>,
      { kind: "list_range" }
    >
      ? true
      : false
  >,
];

/** The layer declaration agrees with the schema and stays View-only. */
export type LayerTypeChecks = [
  Assert<
    [Exact<Wire.Layer>] extends [Exact<z.infer<typeof Schema.layer>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.layer>>] extends [Exact<Wire.Layer>]
      ? true
      : false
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
    [Exact<Wire.Multiline>] extends [Exact<z.infer<typeof Schema.multiline>>]
      ? true
      : false
  >,
  Assert<
    [Exact<z.infer<typeof Schema.multiline>>] extends [Exact<Wire.Multiline>]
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

/** `Key` is a create key of exactly these kinds, as Rust's decoder has it (CTL-1). */
type KindsWith<Key extends string> = {
  [Tag in Exclude<keyof Kind, "raw">]-?: Key extends keyof NonNullable<
    Kind[Tag]
  >
    ? Tag
    : never;
}[Exclude<keyof Kind, "raw">];
type Same<Left, Right> = [Left] extends [Right]
  ? [Right] extends [Left]
    ? true
    : false
  : false;

/** The focus op, `animated`, the v69 interests and their events (CTL-1). */
export type FocusScrollLayoutTypeChecks = [
  Assert<{ op: "focus"; id: number; focused: false } extends Op ? true : false>,
  Reject<{ op: "focus"; id: number } extends Op ? true : false>,
  Reject<{ op: "focus"; focused: true } extends Op ? true : false>,
  Reject<{ op: "focus"; id: number; focused: 1 } extends Op ? true : false>,
  Reject<{ op: "focus"; id: number; focused: null } extends Op ? true : false>,
  Assert<
      | { op: "scroll_list"; id: number; index: number; animated: false }
      | { op: "scroll_list"; id: number; offset: number; animated: true }
      | {
          op: "scroll_list";
          id: number;
          end: true;
          animated: boolean;
        } extends Op
      ? true
      : false
  >,
  // `animated` is no target, and is absent rather than null or undefined.
  Reject<
    { op: "scroll_list"; id: number; animated: true } extends Op ? true : false
  >,
  Reject<
    { op: "scroll_list"; id: number; end: true; animated: null } extends Op
      ? true
      : false
  >,
  Reject<
    { op: "scroll_list"; id: number; end: true; animated: undefined } extends Op
      ? true
      : false
  >,
  Assert<Same<KindsWith<"stick_to_end">, "view">>,
  Assert<Same<KindsWith<"at_end_change">, "view">>,
  Assert<Same<KindsWith<"default_action">, "view">>,
  Assert<
    Same<KindsWith<"layout_change">, "view" | "text" | "text_input" | "image">
  >,
  Reject<{ stick_to_end: 1 } extends Props ? true : false>,
  Reject<{ at_end_change: null } extends Props ? true : false>,
  Reject<{ default_action: 1 } extends Props ? true : false>,
  Reject<{ layout_change: undefined } extends Props ? true : false>,
  Reject<{ stick_to_end: { set: 1 } } extends PropsPatch ? true : false>,
  Reject<{ at_end_change: { set: null } } extends PropsPatch ? true : false>,
  Reject<{ default_action: true } extends PropsPatch ? true : false>,
  Reject<{ layout_change: true } extends PropsPatch ? true : false>,
  // Unlike `windowed`, the list's field is a plain boolean in both shapes.
  Assert<
      | { axis: "vertical"; item_extent: number; stick_to_end: false }
      | {
          axis: "vertical";
          estimated_item_extent: number;
          windowed: true;
          stick_to_end: true;
        } extends Wire.ListConfig
      ? true
      : false
  >,
  Assert<
    Same<
      Extract<Exact<Wire.Event>, { kind: "layout_change" | "at_end_change" }>,
      Extract<SchemaEvent, { kind: "layout_change" | "at_end_change" }>
    >
  >,
  Assert<
    Same<
      Extract<Wire.Event, { kind: "layout_change" }>["priority"],
      "continuous"
    >
  >,
  Assert<
    Same<
      Extract<Wire.Event, { kind: "at_end_change" }>["priority"],
      "continuous"
    >
  >,
];
