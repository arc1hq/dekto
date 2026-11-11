import { expect, test } from "vitest";
import {
  type AccessibilityProps,
  accessibilityDeclaration,
  accessibilityEqual,
} from "./accessibility.js";
import { accessibility as accessibilitySchema } from "./protocol.schema.js";
import type {
  ImageProps,
  PressableProps,
  ScrollViewProps,
  TextInputProps,
  TextProps,
  ViewProps,
} from "./renderer.js";

const everyField: AccessibilityProps = {
  accessibilityRole: "checkbox",
  accessibilityLabel: "Remember me",
  "aria-label": "Remember",
  accessibilityHint: "Keeps you signed in",
  accessibilityState: {
    disabled: true,
    selected: false,
    checked: "mixed",
    expanded: true,
    busy: true,
  },
  accessibilityElementsHidden: false,
  "aria-hidden": true,
};
// Every host component takes the same props.
const scroll: ScrollViewProps = everyField;
const view: ViewProps = everyField;
const text: TextProps = everyField;
const pressable: PressableProps = everyField;
const input: TextInputProps = everyField;
const image: ImageProps = { source: { bundle: "a.png" }, ...everyField };
void [scroll, view, text, pressable, input, image];

// @ts-expect-error: roles are a closed catalogue.
const unknownRole: ViewProps = { accessibilityRole: "slider" };
// @ts-expect-error: checked is a boolean or "mixed".
const stringChecked: TextProps = { accessibilityState: { checked: "true" } };
// @ts-expect-error: labels are strings.
const numericLabel: PressableProps = { accessibilityLabel: 1 };
// @ts-expect-error: aria-hidden is a boolean.
const stringHidden: ImageProps = { source: { file: "a" }, "aria-hidden": "x" };
// @ts-expect-error: state has no pressed field.
const extraState: TextInputProps = { accessibilityState: { pressed: true } };
void [unknownRole, stringChecked, numericLabel, stringHidden, extraState];

test("ARIA aliases take precedence and undefined does not count as set", () => {
  expect(accessibilityDeclaration(everyField)).toEqual({
    role: "checkbox",
    label: "Remember",
    hint: "Keeps you signed in",
    hidden: true,
    state: {
      disabled: true,
      selected: false,
      checked: "mixed",
      expanded: true,
      busy: true,
    },
  });
  expect(
    accessibilityDeclaration({
      "aria-hidden": false,
      accessibilityElementsHidden: true,
    }),
  ).toBeUndefined();
  const fallback = { accessibilityLabel: "Name" } as AccessibilityProps;
  Object.assign(fallback, { "aria-label": undefined });
  expect(accessibilityDeclaration(fallback)).toEqual({ label: "Name" });
});

test("canonical declarations omit everything that equals absence", () => {
  expect(accessibilityDeclaration({})).toBeUndefined();
  expect(
    accessibilityDeclaration({
      accessibilityLabel: "",
      accessibilityHint: "",
      accessibilityElementsHidden: false,
      accessibilityState: { disabled: false, busy: false },
    }),
  ).toBeUndefined();
  // Tri-state fields keep an explicit false: "not selected" is not "not selectable".
  expect(
    accessibilityDeclaration({
      accessibilityState: { selected: false, expanded: false, checked: false },
    }),
  ).toEqual({ state: { selected: false, expanded: false, checked: false } });
  expect(accessibilityDeclaration({ accessibilityRole: "none" })).toEqual({
    role: "none",
  });
});

test("every canonical declaration is a valid wire value", () => {
  for (const props of [
    everyField,
    { accessibilityRole: "textbox" as const },
    { accessibilityState: { checked: true } },
  ])
    expect(
      accessibilitySchema.safeParse(accessibilityDeclaration(props)).success,
    ).toBe(true);
});

test("equality compares every field of canonical declarations", () => {
  const base = accessibilityDeclaration(everyField);
  expect(accessibilityEqual(base, accessibilityDeclaration(everyField))).toBe(
    true,
  );
  expect(accessibilityEqual(undefined, undefined)).toBe(true);
  expect(accessibilityEqual(base, undefined)).toBe(false);
  for (const change of [
    { accessibilityRole: "radio" as const },
    { "aria-label": "Other" },
    { accessibilityHint: "Other" },
    { "aria-hidden": false },
    { accessibilityState: {} },
    { accessibilityState: { ...everyField.accessibilityState, busy: false } },
    { accessibilityState: { ...everyField.accessibilityState, checked: true } },
    {
      accessibilityState: { ...everyField.accessibilityState, selected: true },
    },
    {
      accessibilityState: { ...everyField.accessibilityState, expanded: false },
    },
    {
      accessibilityState: { ...everyField.accessibilityState, disabled: false },
    },
  ])
    expect(
      accessibilityEqual(
        base,
        accessibilityDeclaration({ ...everyField, ...change }),
      ),
    ).toBe(false);
});
