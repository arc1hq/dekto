import type { FocusProps } from "./focus-props.js";
import type { ReactNode } from "react";
import type { ChangeTextEvent, ListConfig, Scroll, Style } from "./protocol.js";
import type { StyleInput, TextStyle, ViewStyle } from "./style.js";
/** Host props share a wire-compatible style input; component validation enforces kind. */
export interface HostProps extends FocusProps<ViewStyle | TextStyle> {
  children?: ReactNode;
  style?: StyleInput<ViewStyle | TextStyle>;
  /** Applied natively over `style` while hovered; JS is never told. */
  hoverStyle?: StyleInput<ViewStyle | TextStyle>;
  /** Applied natively over `style` and `hoverStyle` while pressed; JS is never told. */
  pressedStyle?: StyleInput<ViewStyle | TextStyle>;
  hidden?: boolean;
  onPress?: () => void;
  /** Set by ScrollView on its viewport View; a Text with it is rejected. */
  scroll?: Scroll;
  list?: ListConfig;
  defaultValue?: string;
  placeholder?: string;
  editable?: boolean;
  maxLength?: number;
  onChangeText?: (
    text: string,
    metadata: Omit<ChangeTextEvent, "text">,
  ) => void;
  onSubmit?: () => void;
}

import { normalizeOverlay, normalizeStyle } from "./style.js";

interface Children {
  first: ChildNode | null;
  last: ChildNode | null;
}
interface ChildLinks {
  id: number | null;
  parent: ParentNode | null;
  previous: ChildNode | null;
  next: ChildNode | null;
  attached: boolean;
  hidden: boolean;
}
export interface RootNode extends Children {
  type: "Root";
  id: number;
}
/** Normalized wire styles of an element, kept to diff against the next props. */
interface Styles {
  style: Style;
  hoverStyle: Style;
  focusStyle: Style;
  pressedStyle: Style;
}
export interface ViewNode extends ChildLinks, Children, Styles {
  type: "View";
  props: HostProps;
}
export interface TextNode extends ChildLinks, Children, Styles {
  type: "Text";
  props: HostProps;
}
export interface RawNode extends ChildLinks {
  type: "Raw";
  text: string;
}
export interface TextInputNode extends ChildLinks, Children, Styles {
  type: "TextInput";
  props: HostProps;
}
export type ElementNode = ViewNode | TextNode | TextInputNode;
export type ChildNode = ElementNode | RawNode;
export type ParentNode = RootNode | ElementNode;
export type Node = RootNode | ChildNode;
export function makeElement(
  type: "View" | "Text" | "TextInput",
  props: HostProps,
): ElementNode {
  const fields = {
    props,
    style: normalizeStyle(props.style, type),
    hoverStyle: normalizeOverlay(
      props.style,
      props.hoverStyle,
      type,
      "hoverStyle",
    ),
    focusStyle: normalizeOverlay(
      props.style,
      props.focusStyle,
      type,
      "focusStyle",
    ),
    pressedStyle: normalizeOverlay(
      props.style,
      props.pressedStyle,
      type,
      "pressedStyle",
    ),
    id: null,
    parent: null,
    previous: null,
    next: null,
    first: null,
    last: null,
    attached: false,
    hidden: false,
  };
  return { ...fields, type };
}
export function makeRaw(text: string): RawNode {
  return {
    type: "Raw",
    text,
    id: null,
    parent: null,
    previous: null,
    next: null,
    attached: false,
    hidden: false,
  };
}
export function nativeId(instance: Node): number {
  if (instance.id === null)
    throw new Error("Tansy internal invariant: native node has no identity");
  return instance.id;
}
export function unlink(child: ChildNode): void {
  const parent = child.parent;
  if (!parent) return;
  if (child.previous) child.previous.next = child.next;
  else parent.first = child.next;
  if (child.next) child.next.previous = child.previous;
  else parent.last = child.previous;
  child.parent = child.previous = child.next = null;
}
export function link(
  parent: ParentNode,
  child: ChildNode,
  before: ChildNode | null = null,
): void {
  unlink(child);
  child.parent = parent;
  child.next = before;
  child.previous = before ? before.previous : parent.last;
  if (child.previous) child.previous.next = child;
  else parent.first = child;
  if (before) before.previous = child;
  else parent.last = child;
}
