import { createElement, type Dispatch, type SetStateAction } from "react";
import {
  ComboBox,
  Picker,
  type PickerProps,
  RadioGroup,
  type RadioGroupProps,
  SegmentedControl,
} from "./index.js";

// `pnpm -r typecheck` fails if any accepted shape below stops type-checking or any rejected
// one starts to. The selection's type is inferred from `selectedValue` (or `value`), so a
// `useState` setter is a handler. A call resolves a generic component as JSX does, which
// `createElement` does not, so the cases call the components in functions never run.

// What `useState` gives an app for each kind of selection.
declare const size: string;
declare const setSize: Dispatch<SetStateAction<string>>;
declare const letter: "s" | "m";
declare const setLetter: Dispatch<SetStateAction<"s" | "m">>;
declare const count: number;
declare const setCount: Dispatch<SetStateAction<number>>;
declare const maybe: string | undefined;
declare const setMaybe: Dispatch<SetStateAction<string | undefined>>;
declare const mixed: string | number;
declare const setMixed: Dispatch<SetStateAction<string | number>>;
declare const nullable: string | null;
declare const setNullable: Dispatch<SetStateAction<string | null>>;

/** A handler written for the old signature, which still type-checks everywhere. */
const either = (value: string | number, index: number) => void [value, index];

export const pickerValueChecks = [
  () => Picker({ selectedValue: size, onValueChange: setSize }),
  () => Picker({ selectedValue: letter, onValueChange: setLetter }),
  () => Picker({ selectedValue: count, onValueChange: setCount }),
  () => Picker({ selectedValue: maybe, onValueChange: setMaybe }),
  () => Picker({ selectedValue: mixed, onValueChange: setMixed }),
  () => Picker({ selectedValue: letter, onValueChange: either }),
  () => Picker({ onValueChange: either }),
  // The value a handler receives has the selection's type.
  () =>
    Picker({
      selectedValue: letter,
      onValueChange: (value) => {
        const exact: "s" | "m" = value;
        setLetter(exact);
      },
    }),
  // An annotated props object keeps its `string | number` default.
  () => {
    const props: PickerProps = { selectedValue: 1, onValueChange: either };
    return Picker(props);
  },
  // @ts-expect-error: a number setter cannot take the string a string selection gives it.
  () => Picker({ selectedValue: size, onValueChange: setCount }),
  // @ts-expect-error: null is no selection Picker accepts; leave it out or pass undefined.
  () => Picker({ selectedValue: nullable, onValueChange: setNullable }),
  // @ts-expect-error: a selection is a string or a number.
  () => Picker({ selectedValue: true }),
  createElement(Picker, { selectedValue: "s", onValueChange: either }),
];

export const radioValueChecks = [
  () => RadioGroup({ value: size, onValueChange: setSize }),
  () => RadioGroup({ value: letter, onValueChange: setLetter }),
  () => RadioGroup({ value: count, onValueChange: setCount }),
  () => RadioGroup({ value: maybe, onValueChange: setMaybe }),
  () => RadioGroup({ value: mixed, onValueChange: setMixed }),
  () => RadioGroup({ value: count, onValueChange: either }),
  () => {
    const props: RadioGroupProps = { value: "a", onValueChange: either };
    return RadioGroup(props);
  },
  // @ts-expect-error: a number setter cannot take the string a string selection gives it.
  () => RadioGroup({ value: size, onValueChange: setCount }),
  // @ts-expect-error: null is no selection RadioGroup accepts.
  () => RadioGroup({ value: nullable, onValueChange: setNullable }),
];

// SegmentedControl reports a segment's label, whose type it infers from `values`, so a
// literal union's setter takes it. ComboBox is generic over its items already.
declare const labels: string[];
declare const fruits: readonly { name: string }[];
declare const setFruit: Dispatch<SetStateAction<{ name: string } | undefined>>;
export const otherSelectionChecks = [
  () => SegmentedControl({ values: ["s", "m"], onValueChange: setLetter }),
  () =>
    SegmentedControl({
      values: ["s", { label: "m", enabled: false }],
      onValueChange: setLetter,
    }),
  () => SegmentedControl({ values: ["s", "m"], onValueChange: setSize }),
  () => SegmentedControl({ values: labels, onValueChange: setSize }),
  // @ts-expect-error: any string of an array of strings may come, not only "s" or "m".
  () => SegmentedControl({ values: labels, onValueChange: setLetter }),
  // @ts-expect-error: "x" is no value of the setter's.
  () => SegmentedControl({ values: ["s", "x"], onValueChange: setLetter }),
  () =>
    ComboBox({
      items: fruits,
      onSelect: setFruit,
      onChangeText: setSize,
      itemText: (fruit) => fruit.name,
    }),
];
