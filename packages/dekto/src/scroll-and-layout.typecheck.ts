import { createElement, createRef } from "react";
import {
  Image,
  type ImageProps,
  type LayoutEvent,
  Pressable,
  ScrollView,
  type ScrollViewHandle,
  type ScrollViewProps,
  SearchField,
  type SearchFieldProps,
  Text,
  TextInput,
  View,
  type ViewHandle,
  type ViewProps,
} from "./index.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check.
const onLayout = ({ nativeEvent: { layout } }: LayoutEvent): number =>
  layout.x + layout.y + layout.width + layout.height;
const source = { bundle: "logo.png" };
createElement(View, { onLayout });
createElement(Text, { onLayout });
createElement(Image, { onLayout, source });
createElement(TextInput, { onLayout });
createElement(TextInput, { onLayout, multiline: true });
createElement(Pressable, { onLayout });

const ref = createRef<ScrollViewHandle>();
createElement(ScrollView, { ref, onLayout, stickToEnd: true });
createElement(ScrollView, { ref: (handle) => handle?.scrollToEnd() });
createElement(ScrollView, { ref: () => () => {} });
createElement(ScrollView, {
  onAtEndChange: (atEnd) => {
    const answer: boolean = atEnd;
    void answer;
  },
});
ref.current?.scrollTo({ y: 0 });
ref.current?.scrollTo({ x: 0, animated: true });
ref.current?.scrollToEnd({ animated: false });

// @ts-expect-error: scrollTo takes an object, not React Native's old numbers.
ref.current?.scrollTo(0);
// @ts-expect-error: a ScrollView's handle moves its content and takes no focus.
ref.current?.focus();
// @ts-expect-error: a ScrollView's ref holds no ViewHandle.
const focusRef: ScrollViewProps = { ref: createRef<ViewHandle>() };
// @ts-expect-error: a View's ref holds no scroll handle.
const viewRef: ViewProps = { ref };
// @ts-expect-error: only a ScrollView stays at its end.
const following: ViewProps = { stickToEnd: true };
// @ts-expect-error: a ScrollView scrolls one axis, the one `horizontal` names.
const both: ScrollViewProps = { scroll: "both" };
// @ts-expect-error: the callback takes the event, not a frame.
const frame: ImageProps = { source, onLayout: (width: number) => width };
// @ts-expect-error: the frame would be that of the field inside the SearchField.
const search: SearchFieldProps = { onLayout };
void [focusRef, viewRef, following, both, frame, search, SearchField];
