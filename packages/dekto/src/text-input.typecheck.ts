import { createElement } from "react";
import { ComboBox } from "./combo-box.js";
import { TextInput, type TextInputProps } from "./components.js";
import { SearchField } from "./search-field.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check.
declare const flag: boolean;

const singleLine: TextInputProps = { defaultValue: "a", onSubmit: () => {} };
const explicitSingleLine: TextInputProps = {
  multiline: false,
  submitBehavior: "submit",
};
const notes: TextInputProps = { multiline: true, maxNumberOfLines: 8 };
const fixedRows: TextInputProps = { multiline: true, numberOfLines: 4 };
const composer: TextInputProps = {
  multiline: true,
  submitBehavior: "submit",
  value: "draft",
  onChangeText: (text) => void text,
};
// A runtime flag selects the mode as long as no multiline-only prop rides along.
const dynamicMode: TextInputProps = { multiline: flag, placeholder: "Type" };
const element = createElement(TextInput, {
  multiline: true,
  numberOfLines: 2,
  submitBehavior: "newline",
});

// "Show password" is a boolean state.
const password: TextInputProps = { secureTextEntry: flag, value: "" };
const singlePassword: TextInputProps = {
  multiline: false,
  secureTextEntry: true,
};

// @ts-expect-error: a multiline input cannot hide its text.
const secretNotes: TextInputProps = { multiline: true, secureTextEntry: true };
// @ts-expect-error: a boolean flag may be true, so it cannot hide the text.
const dynamicSecret: TextInputProps = {
  multiline: flag,
  secureTextEntry: true,
};
// @ts-expect-error: secureTextEntry is a boolean.
const textSecret: TextInputProps = { secureTextEntry: "yes" };
// @ts-expect-error: `secure` is the wire's name, not a prop.
const wireName: TextInputProps = { secure: true };
// @ts-expect-error: a search field never hides its text.
const secretSearch = createElement(SearchField, { secureTextEntry: true });
const secretCombo = createElement(ComboBox, {
  items: [],
  // @ts-expect-error: a combo box never hides its text.
  secureTextEntry: true,
});

// @ts-expect-error: numberOfLines needs multiline.
const rowsWithoutMultiline: TextInputProps = { numberOfLines: 3 };
// @ts-expect-error: maxNumberOfLines needs multiline.
const growWithoutMultiline: TextInputProps = { maxNumberOfLines: 3 };
// @ts-expect-error: a single-line input cannot insert newlines on Enter.
const newlineWithoutMultiline: TextInputProps = { submitBehavior: "newline" };
// @ts-expect-error: numberOfLines needs multiline, even when it is spelled out.
const explicitlySingle: TextInputProps = { multiline: false, numberOfLines: 2 };
// @ts-expect-error: a boolean flag may be false, so it cannot carry line counts.
const dynamicRows: TextInputProps = { multiline: flag, numberOfLines: 2 };
const blurAndSubmit: TextInputProps = {
  multiline: true,
  // @ts-expect-error: blurAndSubmit is not supported.
  submitBehavior: "blurAndSubmit",
};
const blurOnSubmit: TextInputProps = {
  multiline: true,
  // @ts-expect-error: blurOnSubmit is not supported.
  blurOnSubmit: true,
};
const textRows: TextInputProps = {
  multiline: true,
  // @ts-expect-error: line counts are numbers.
  numberOfLines: "2",
};
// @ts-expect-error: the component's props reject single-line misuse too.
const misuseElement = createElement(TextInput, { maxNumberOfLines: 2 });

export const textInputTypeChecks = [
  singleLine,
  explicitSingleLine,
  notes,
  fixedRows,
  composer,
  dynamicMode,
  element,
  rowsWithoutMultiline,
  growWithoutMultiline,
  newlineWithoutMultiline,
  explicitlySingle,
  dynamicRows,
  blurAndSubmit,
  blurOnSubmit,
  textRows,
  misuseElement,
  password,
  singlePassword,
  secretNotes,
  dynamicSecret,
  textSecret,
  wireName,
  secretSearch,
  secretCombo,
];
