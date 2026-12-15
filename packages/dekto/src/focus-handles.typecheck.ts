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
import {
  Button,
  type ButtonProps,
  Checkbox,
  type CheckboxProps,
  ComboBox,
  type ComboBoxProps,
  DatePicker,
  type DatePickerProps,
  type ListHandle,
  Picker,
  type PickerProps,
  SearchField,
  type SearchFieldProps,
  SegmentedControl,
  type SegmentedControlProps,
  Slider,
  type SliderProps,
  Stepper,
  type StepperProps,
  Switch,
  type SwitchProps,
  type ViewHandle,
} from "./index.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check.
const ref = createRef<ViewHandle>();
const source = { bundle: "logo.png" };

createElement(View, { ref, autoFocus: true });

// Only what a click would focus, and is not a control with a focus rule of its own, takes
// `"keyboard"` (HUE-1).
const keyboard = { focusable: "keyboard" } as const;
createElement(View, keyboard);
createElement(Text, keyboard);
createElement(Pressable, keyboard);
// @ts-expect-error: an Image's focusable is a boolean.
createElement(Image, { source, ...keyboard });
// @ts-expect-error: a field always takes the caret where it is clicked.
createElement(TextInput, keyboard);
// @ts-expect-error: a Slider's focusable is a boolean.
createElement(Slider, keyboard);
// @ts-expect-error: a Stepper's focusable is a boolean.
createElement(Stepper, keyboard);
// @ts-expect-error: no other name is a way to take focus.
createElement(View, { focusable: "mouse" });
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

// Every control that takes focus takes each form of ref: an object, a callback, and a
// callback that returns a cleanup.
const forms = [
  ref,
  (handle: ViewHandle | null) => handle?.focus(),
  (_handle: ViewHandle | null) => () => {},
];
for (const form of forms) {
  createElement(Button, { ref: form, title: "Save" });
  createElement(Checkbox, { ref: form, value: true });
  createElement(Switch, { ref: form, value: true });
  createElement(Picker, { ref: form });
  createElement(SegmentedControl, { ref: form, values: ["One"] });
  createElement(SearchField, { ref: form, autoFocus: true });
  createElement(ComboBox<string>, {
    ref: form,
    autoFocus: true,
    items: ["One"],
  });
  createElement(Slider, { ref: form });
  createElement(Stepper, { ref: form });
  createElement(DatePicker, { ref: form, calendarOverlay: true });
}

const list = createRef<ListHandle>();
// @ts-expect-error: a Button's ref holds no list handle.
const buttonRef: ButtonProps = { ref: list, title: "Save" };
// @ts-expect-error: a Checkbox's ref holds no list handle.
const checkboxRef: CheckboxProps = { ref: list, value: true };
// @ts-expect-error: a Switch's ref holds no list handle.
const switchRef: SwitchProps = { ref: list, value: true };
// @ts-expect-error: a Picker's ref holds no list handle.
const pickerRef: PickerProps = { ref: list };
// @ts-expect-error: a SegmentedControl's ref holds no list handle.
const segmentsRef: SegmentedControlProps = { ref: list, values: ["One"] };
// @ts-expect-error: a SearchField's ref holds no list handle.
const searchRef: SearchFieldProps = { ref: list };
// @ts-expect-error: a ComboBox's ref holds no list handle.
const comboBoxRef: ComboBoxProps<string> = { ref: list, items: ["One"] };
// @ts-expect-error: a Slider's ref holds no list handle.
const sliderRef: SliderProps = { ref: list };
// @ts-expect-error: a Stepper's ref holds no list handle.
const stepperRef: StepperProps = { ref: list };
// @ts-expect-error: a DatePicker's ref holds no list handle.
const datePickerRef: DatePickerProps = { ref: list };
// @ts-expect-error: a Button takes no autoFocus.
const focusedButton: ButtonProps = { title: "Save", autoFocus: true };
void [buttonRef, checkboxRef, switchRef, pickerRef, segmentsRef, searchRef];
void [comboBoxRef, sliderRef, stepperRef, datePickerRef, focusedButton];
