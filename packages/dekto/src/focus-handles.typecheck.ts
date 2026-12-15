import { createElement, createRef } from "react";
import {
  Image,
  type ImageProps,
  Pressable,
  Text,
  TextInput,
  View,
  type ViewProps,
} from "./components.js";
import type { ViewHandle } from "./focus-props.js";
import type { ListHandle } from "./list.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check.
const ref = createRef<ViewHandle>();
const source = { bundle: "logo.png" };

createElement(View, { ref, autoFocus: true });
createElement(Text, { ref, autoFocus: true });
createElement(Pressable, { ref, autoFocus: true });
createElement(TextInput, { ref, autoFocus: true });
createElement(TextInput, { ref, autoFocus: true, multiline: true });
createElement(Image, { ref, source });
// A callback ref, and one that returns a cleanup.
createElement(View, { ref: (handle) => handle?.focus() });
createElement(View, { ref: () => () => {} });

// @ts-expect-error: a View's ref holds no list handle.
const listRef: ViewProps = { ref: createRef<ListHandle>() };
// @ts-expect-error: autoFocus is a boolean.
const namedFocus: ViewProps = { autoFocus: "autofocus" };
// @ts-expect-error: an Image takes no autoFocus.
const focusedImage: ImageProps = { source, autoFocus: true };
void [listRef, namedFocus, focusedImage];
