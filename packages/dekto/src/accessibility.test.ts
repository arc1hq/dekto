import { expect, test } from "vitest";
import {
  type AccessibilityProps,
  accessibilityDeclaration,
  accessibilityEqual,
} from "./accessibility.js";
import type {
  ImageProps,
  PressableProps,
  ScrollViewProps,
  TextInputProps,
  TextProps,
  ViewProps,
} from "./components.js";
import { accessibility as accessibilitySchema } from "./protocol.schema.js";

const everyField: AccessibilityProps = {
  accessibilityRole: "checkbox",
  accessibilityLabel: "Remember me",
  "aria-label": "Remember",
  accessibilityHint: "Keeps you signed in",
  tooltip: "Stay signed in (⌘R)",
  accessibilityValue: { text: "On" },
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
// @ts-expect-error: tooltips are strings.
const numericTooltip: ScrollViewProps = { tooltip: 1 };
// @ts-expect-error: a value is an object with a text, not a bare string.
const stringValue: ViewProps = { accessibilityValue: "Medium" };
// @ts-expect-error: a value's text is a string.
const numericValue: PressableProps = { accessibilityValue: { text: 2 } };
// @ts-expect-error: combobox is the wire name; other casings are not roles.
const camelRole: PressableProps = { accessibilityRole: "comboBox" };
const combobox: PressableProps = {
  accessibilityRole: "combobox",
  accessibilityValue: { text: "Medium" },
};
void [
  unknownRole,
  stringChecked,
  numericLabel,
  stringHidden,
  extraState,
  numericTooltip,
  stringValue,
  numericValue,
  camelRole,
  combobox,
];

test("ARIA aliases take precedence and undefined does not count as set", () => {
  expect(accessibilityDeclaration(everyField)).toEqual({
    role: "checkbox",
    label: "Remember",
    hint: "Keeps you signed in",
    tooltip: "Stay signed in (⌘R)",
    value: { text: "On" },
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
      tooltip: "",
      accessibilityValue: { text: "" },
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
  // An empty value object or empty text alone is not a declaration.
  expect(accessibilityDeclaration({ accessibilityValue: {} })).toBeUndefined();
  expect(
    accessibilityDeclaration({ accessibilityValue: { text: "" } }),
  ).toBeUndefined();
  // A value alone is a declaration, and a fresh object is copied, not shared.
  const chosen = { text: "Medium" };
  const declared = accessibilityDeclaration({ accessibilityValue: chosen });
  expect(declared).toEqual({ value: { text: "Medium" } });
  expect(declared?.value).not.toBe(chosen);
  // A tooltip alone is a declaration.
  expect(accessibilityDeclaration({ tooltip: "Bold (⌘B)" })).toEqual({
    tooltip: "Bold (⌘B)",
  });
});

test("every canonical declaration is a valid wire value", () => {
  // Text over the 4096-byte bound is cut to it, so even app data that long is a wire
  // value; a lone surrogate becomes U+FFFD.
  expect(accessibilityDeclaration({ tooltip: "a".repeat(4097) })).toEqual({
    tooltip: "a".repeat(4096),
  });
  expect(
    accessibilityDeclaration({
      accessibilityLabel: "x\ud83d",
      accessibilityValue: { text: "a".repeat(4097) },
    }),
  ).toEqual({ label: "x\ufffd", value: { text: "a".repeat(4096) } });
  for (const props of [
    everyField,
    { accessibilityRole: "textbox" as const },
    {
      accessibilityRole: "combobox" as const,
      accessibilityValue: { text: "😀".repeat(1024) },
    },
    { accessibilityState: { checked: true } },
    { tooltip: "a".repeat(4096) },
    { tooltip: "a".repeat(4097), accessibilityHint: "é".repeat(2049) },
    { accessibilityLabel: "\ud83d", accessibilityValue: { text: "\ude00x" } },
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
    { tooltip: "Other" },
    { tooltip: "" },
    { accessibilityValue: { text: "Off" } },
    { accessibilityValue: { text: "" } },
    { accessibilityValue: {} },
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

test("the value schema is an exact object of one bounded string", () => {
  const parse = (value: unknown) =>
    accessibilitySchema.safeParse({ value }).success;
  expect(parse({ text: "Medium" })).toBe(true);
  expect(parse({ text: "a".repeat(4096) })).toBe(true);
  // Absent text is allowed, so later keys can stand alone.
  expect(parse({})).toBe(true);
  expect(parse({ text: "" })).toBe(true);
  for (const rejected of [
    null,
    "Medium",
    1,
    true,
    [],
    [{ text: "Medium" }],
    { text: null },
    { text: 1 },
    { text: ["Medium"] },
    { text: { text: "Medium" } },
    { text: "a".repeat(4097) },
    { text: `${"😀".repeat(1024)}a` },
    { text: "Medium", now: 1 },
    { Text: "Medium" },
    { text: undefined },
  ])
    expect(parse(rejected)).toBe(false);
});

test("equal value text compares equal across fresh objects", () => {
  const left = accessibilityDeclaration({
    accessibilityRole: "combobox",
    accessibilityValue: { text: "Medium" },
  });
  const right = accessibilityDeclaration({
    accessibilityRole: "combobox",
    accessibilityValue: { text: "Medium" },
  });
  expect(left?.value).not.toBe(right?.value);
  expect(accessibilityEqual(left, right)).toBe(true);
  // An empty value equals none.
  expect(
    accessibilityEqual(
      accessibilityDeclaration({ accessibilityRole: "combobox" }),
      accessibilityDeclaration({
        accessibilityRole: "combobox",
        accessibilityValue: { text: "" },
      }),
    ),
  ).toBe(true);
});

test("numeric values validate exact complete safe ranges and preserve zero", () => {
  const accepted = [
    {},
    { text: "" },
    { now: 0, min: 0, max: 0 },
    { text: "Uploading", now: 0.4, min: 0, max: 1 },
    { now: -2.5, min: -Number.MAX_SAFE_INTEGER, max: Number.MAX_SAFE_INTEGER },
  ];
  for (const value of accepted) {
    expect(
      accessibilitySchema.safeParse({ role: "progressbar", value }).success,
    ).toBe(true);
    const declaration = accessibilityDeclaration({
      accessibilityRole: "progressbar",
      accessibilityValue: value,
    });
    expect(
      accessibilityEqual(
        declaration,
        accessibilityDeclaration({
          accessibilityRole: "progressbar",
          accessibilityValue: { ...value },
        }),
      ),
    ).toBe(true);
  }
  const zeros = accessibilityDeclaration({
    accessibilityValue: { now: -0, min: -0, max: -0 },
  })?.value;
  expect(zeros).toEqual({ now: 0, min: 0, max: 0 });
  expect(Object.is(zeros?.now, -0)).toBe(false);
  expect(
    accessibilityEqual(
      { value: { now: 0, min: 0, max: 1 } },
      { value: { now: 1, min: 0, max: 1 } },
    ),
  ).toBe(false);
  for (const value of [
    null,
    [],
    1,
    { now: 0 },
    { min: 0 },
    { max: 1 },
    { now: 0, min: 0 },
    { now: 0, max: 1 },
    { min: 0, max: 1 },
    { now: 2, min: 0, max: 1 },
    { now: 0, min: 1, max: 2 },
    ...[
      NaN,
      Infinity,
      -Infinity,
      Number.MAX_SAFE_INTEGER + 1,
      -Number.MAX_SAFE_INTEGER - 1,
      null,
      undefined,
      "0",
      false,
      [],
    ].map((now) => ({ now, min: 0, max: 1 })),
    { now: 0, min: 0, max: 1, extra: 0 },
  ]) {
    expect(
      accessibilitySchema.safeParse({ value }).success,
      JSON.stringify(value),
    ).toBe(false);
    expect(() =>
      accessibilityDeclaration({ accessibilityValue: value as never }),
    ).toThrow(TypeError);
  }
});
