import { createElement } from "react";
import {
  RadioGroup,
  type RadioGroupProps,
  SegmentedControl,
  type SegmentedControlProps,
} from "./index.js";

const segments: SegmentedControlProps = {
  values: [
    "First",
    { label: "Second", enabled: false, accessibilityLabel: "Second choice" },
  ],
  selectedIndex: -1,
  selectionFollowsFocus: true,
  accessibilityRole: "tablist",
  onChange: (event) => void event.nativeEvent.selectedSegmentIndex,
  onValueChange: (value: string, index: number) => void [value, index],
  fontStyle: { fontSize: 13 },
  activeFontStyle: { fontWeight: "bold" },
};
const radios: RadioGroupProps = {
  value: 1,
  orientation: "horizontal",
  onValueChange: (value: string | number, index: number) => void [value, index],
  children: createElement(RadioGroup.Item, { value: 1, label: "One" }),
};
// @ts-expect-error: values are required.
const missingValues: SegmentedControlProps = {};
const stringIndex: SegmentedControlProps = {
  values: ["One"],
  // @ts-expect-error: selection is an index, never a label.
  selectedIndex: "One",
};
// @ts-expect-error: momentary selection is not supported.
const momentary: SegmentedControlProps = { values: ["One"], momentary: true };
const appearance: SegmentedControlProps = {
  values: ["One"],
  // @ts-expect-error: appearance is not supported.
  appearance: "dark",
};
const role: SegmentedControlProps = {
  values: ["One"],
  // @ts-expect-error: group roles are restricted to radio or tab semantics.
  accessibilityRole: "button",
};
// @ts-expect-error: radio values are strings or numbers.
const radioValue: RadioGroupProps = { value: true };
// @ts-expect-error: both is not a layout orientation.
const orientation: RadioGroupProps = { orientation: "both" };
// @ts-expect-error: an item requires a label.
const unlabelled = createElement(RadioGroup.Item, { value: 1 });
export const selectionTypeChecks = [
  segments,
  radios,
  missingValues,
  stringIndex,
  momentary,
  appearance,
  role,
  radioValue,
  orientation,
  unlabelled,
  createElement(SegmentedControl, segments),
];
