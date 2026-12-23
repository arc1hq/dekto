import {
  Button as NativeButton,
  Stepper,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { blockJs } from "../stall.js";

/** How long card 39's stall button blocks the JS thread. */
const STEPPER_STALL_MS = 3_000;

/** A caption after a row's stepper wraps rather than run past a narrow card. */
const rowCaption = { minWidth: 0 } as const;

/** Card 39's minutes field text for a value, as the stepper reports it. */
function minutesText(value: number): string {
  return String(value).padStart(2, "0");
}

export function StepperSection(): ReactNode {
  const styles = useStyles();
  const [copies, setCopies] = useState(1);
  const [minutes, setMinutes] = useState(30);
  const [minutesDraft, setMinutesDraft] = useState(minutesText(30));
  const [reported, setReported] = useState<number | null>(null);
  const [stalls, setStalls] = useState(0);
  const stepMinutes = (value: number) => {
    setMinutes(value);
    setMinutesDraft(minutesText(value));
  };
  // The field edits the same value; text that is not a whole minute stays a draft.
  const typeMinutes = (text: string) => {
    setMinutesDraft(text);
    const value = Number(text);
    if (/^\d{1,2}$/.test(text) && value <= 59) setMinutes(value);
  };
  return (
    <Card number={39} title="Stepper" accent={accents.controls}>
      <Text style={styles.caption}>
        Native arrows: click one, hold it to repeat after 500 ms, or Tab to it
        and press Up or Down. The arrows draw no number; each value below is a
        JS Text or TextInput beside them.
      </Text>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>{`Copies: ${copies}`}</Text>
        <Stepper
          value={copies}
          onValueChange={setCopies}
          minimumValue={1}
          maximumValue={99}
          wraps={false}
          accessibilityLabel="Copies"
        />
        <Text style={[styles.caption, rowCaption]}>
          1 to 99, stops at the ends
        </Text>
      </View>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>Minutes:</Text>
        <TextInput
          value={minutesDraft}
          onChangeText={typeMinutes}
          maxLength={2}
          accessibilityLabel="Minutes field"
          style={styles.stepperField}
          focusStyle={styles.fieldFocus}
        />
        <Stepper
          value={minutes}
          onValueChange={stepMinutes}
          maximumValue={59}
          wraps
          accessibilityLabel="Minutes"
        />
        <Text style={[styles.caption, rowCaption]}>0 to 59, wraps 59 → 0</Text>
      </View>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>Disabled: 5</Text>
        <Stepper defaultValue={5} disabled accessibilityLabel="Disabled" />
      </View>
      <View style={styles.row}>
        <Text style={styles.stepperValue}>Uncontrolled:</Text>
        <Stepper
          defaultValue={10}
          step={5}
          maximumValue={100}
          onValueChange={setReported}
          accessibilityLabel="Uncontrolled, steps of 5"
        />
        <Text style={styles.stepperReadout}>
          {reported === null ? "no change yet" : String(reported)}
        </Text>
      </View>
      <View style={styles.row}>
        <NativeButton
          title="Stall JS 3 s"
          onPress={() => {
            blockJs(STEPPER_STALL_MS);
            setStalls((value) => value + 1);
          }}
        />
        <Text style={styles.caption}>{`stalls ${stalls}`}</Text>
      </View>
      <Text style={styles.caption}>
        While JS is stalled the arrows, hold-to-repeat and keys keep stepping
        natively, but every number on this card is JS and freezes. When JS
        returns it receives only the latest value and the readouts jump to it.
      </Text>
    </Card>
  );
}
