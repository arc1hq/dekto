import type { AccessibilityProps } from "./accessibility.js";
import type {
  ImageProps,
  PressableProps,
  TextInputProps,
  TextProps,
  ViewProps,
} from "./components.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check.

// A search field is a TextInput's role: SearchField renders one.
const search: TextInputProps = { accessibilityRole: "searchbox" };
const multilineSearch: TextInputProps = {
  multiline: true,
  accessibilityRole: "searchbox",
};
const button: ViewProps = { accessibilityRole: "button" };
const textbox: PressableProps = { accessibilityRole: "textbox" };

// @ts-expect-error: native refuses searchbox on a View.
const viewSearch: ViewProps = { accessibilityRole: "searchbox" };
// @ts-expect-error: native refuses searchbox on a Pressable's View.
const pressableSearch: PressableProps = { accessibilityRole: "searchbox" };
// @ts-expect-error: native refuses searchbox on a Text.
const textSearch: TextProps = { accessibilityRole: "searchbox" };
const imageSearch: ImageProps = {
  source: { bundle: "a.png" },
  // @ts-expect-error: native refuses searchbox on an Image.
  accessibilityRole: "searchbox",
};
// @ts-expect-error: every other component takes these props, and none is a TextInput.
const sharedSearch: AccessibilityProps = { accessibilityRole: "searchbox" };

export const accessibilityRoleShapes = [
  search,
  multilineSearch,
  button,
  textbox,
  viewSearch,
  pressableSearch,
  textSearch,
  imageSearch,
  sharedSearch,
];
