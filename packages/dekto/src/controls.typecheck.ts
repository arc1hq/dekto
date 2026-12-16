import type {
  ActivityIndicatorProps,
  ButtonProps,
  CheckboxProps,
  SliderProps,
  StepperProps,
  SwitchProps,
} from "./controls.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check.
const checkbox: CheckboxProps = {
  value: "mixed",
  onValueChange: (value: boolean) => void value,
  color: "#ff0000",
  disabled: false,
  "aria-label": "All",
};
const toggle: SwitchProps = {
  value: true,
  onValueChange: () => {},
  trackColor: { true: "#00ff00" },
  thumbColor: "#ffffff",
};

const wrongCheckboxHandler: CheckboxProps = {
  value: true,
  // @ts-expect-error: the handler receives a boolean, never the "mixed" state.
  onValueChange: (value: "mixed") => void value,
};
const stringHandler: SwitchProps = {
  value: false,
  // @ts-expect-error: the handler receives a boolean.
  onValueChange: (value: string) => void value,
};
// @ts-expect-error: a Switch has no mixed state.
const mixedSwitch: SwitchProps = { value: "mixed" };
// @ts-expect-error: the value is a boolean or "mixed", not a string.
const stringValue: CheckboxProps = { value: "true" };
// @ts-expect-error: value is required; the app owns the state.
const missingValue: SwitchProps = { onValueChange: () => {} };
// @ts-expect-error: track colours are keyed by state.
const trackArray: SwitchProps = { value: true, trackColor: ["#000", "#fff"] };

export const controlTypeChecks = [
  checkbox,
  toggle,
  wrongCheckboxHandler,
  stringHandler,
  mixedSwitch,
  stringValue,
  missingValue,
  trackArray,
];

const indicator: ActivityIndicatorProps = {
  size: 28,
  animating: false,
  accessibilityLabel: "Loading",
};
// @ts-expect-error: only small, large or a numeric diameter are valid.
const badIndicatorSize: ActivityIndicatorProps = { size: "medium" };
// @ts-expect-error: native stopped indicators always hide their arc and keep their box.
const stoppedVisibility: ActivityIndicatorProps = { hidesWhenStopped: false };
export const indicatorTypeChecks = [
  indicator,
  badIndicatorSize,
  stoppedVisibility,
];

const slider: SliderProps = {
  defaultValue: 0.5,
  minimumValue: 0,
  maximumValue: 1,
  step: 0.1,
  disabled: false,
  minimumTrackTintColor: "#fff",
  maximumTrackTintColor: "#000",
  thumbTintColor: "red",
  onValueChange: (value) => void value,
  onSlidingStart: (value) => void value,
  onSlidingComplete: (value) => void value,
  focusable: true,
  "aria-label": "Volume",
};
const controlledSlider: SliderProps = { value: 0.5 };
// @ts-expect-error: controlled value and defaultValue are mutually exclusive.
const conflictingSlider: SliderProps = { value: 0.5, defaultValue: 0 };
// @ts-expect-error: numeric range values only.
const badSliderRange: SliderProps = { minimumValue: "0" };
const badSliderCallback: SliderProps = {
  // @ts-expect-error: callbacks receive numbers.
  onSlidingComplete: (value: string) => void value,
};
// @ts-expect-error: colours use strings.
const badSliderColor: SliderProps = { thumbTintColor: [255, 0, 0, 255] };
// @ts-expect-error: disabled is boolean.
const badSliderDisabled: SliderProps = { disabled: 1 };
export const sliderTypeChecks = [
  slider,
  controlledSlider,
  conflictingSlider,
  badSliderRange,
  badSliderCallback,
  badSliderColor,
  badSliderDisabled,
];

const button: ButtonProps = {
  title: "Save",
  onPress: () => {},
  color: "#007AFF",
  variant: "accent",
  destructive: false,
  tooltip: "Save",
  "aria-label": "Save document",
};
// @ts-expect-error: a visible title is required.
const missingButtonTitle: ButtonProps = {};
// @ts-expect-error: titles must be strings.
const numberButtonTitle: ButtonProps = { title: 42 };
// @ts-expect-error: Button accepts named props, not arbitrary styles.
const styledButton: ButtonProps = { title: "Save", style: { width: 100 } };
// @ts-expect-error: a variant is one of three.
const unknownButtonVariant: ButtonProps = { title: "Save", variant: "filled" };
// @ts-expect-error: isDefault is a boolean.
const stringDefaultButton: ButtonProps = { title: "Save", isDefault: "yes" };
export const buttonTypeChecks = [
  button,
  missingButtonTitle,
  numberButtonTitle,
  styledButton,
  unknownButtonVariant,
  stringDefaultButton,
];

const stepper: StepperProps = {
  value: 3,
  onValueChange: (value: number) => void value,
  minimumValue: 1,
  maximumValue: 99,
  step: 1,
  wraps: false,
  autorepeat: true,
  disabled: false,
  hidden: false,
  focusable: true,
  focusStyle: { borderColor: "#000" },
  style: { marginLeft: 4 },
  accessibilityLabel: "Copies",
};
const uncontrolledStepper: StepperProps = { defaultValue: 30 };
// @ts-expect-error: value and defaultValue are exclusive; the mode is fixed at mount.
const conflictingStepper: StepperProps = { value: 1, defaultValue: 0 };
// @ts-expect-error: bounds are numbers.
const badStepperRange: StepperProps = { maximumValue: "9" };
// @ts-expect-error: wraps is a boolean.
const badStepperWraps: StepperProps = { wraps: 1 };
const badStepperCallback: StepperProps = {
  // @ts-expect-error: the callback receives a number.
  onValueChange: (value: string) => void value,
};
// @ts-expect-error: the arrows-only leaf has no press handler.
const pressStepper: StepperProps = { onPress: () => {} };
// @ts-expect-error: the leaf draws no number, so it formats nothing.
const formattedStepper: StepperProps = { formatValue: String };
// @ts-expect-error: Stepper takes no children; show the value beside it.
const stepperChildren: StepperProps = { children: "3" };
export const stepperTypeChecks = [
  stepper,
  uncontrolledStepper,
  conflictingStepper,
  badStepperRange,
  badStepperWraps,
  badStepperCallback,
  pressStepper,
  formattedStepper,
  stepperChildren,
];
