import { Pressable, ProgressBar, Text } from "dekto";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

/** Fractions the ProgressBar card steps through; 1.0000001 shows the clamp at full. */
const progressSteps = [0, 0.4, 1.0000001] as const;

export function ProgressSection(): ReactNode {
  const styles = useStyles();
  const [step, setStep] = useState(1);
  const value = progressSteps[step % progressSteps.length] ?? 0;
  return (
    <Card number={20} title="ProgressBar" accent={accents.controls}>
      <Text style={styles.caption}>
        Two Views: the track is one progressbar semantic with a numeric value
        from 0 to 1; the hidden fill snaps to the new width.
      </Text>
      <ProgressBar value={value} accessibilityLabel="Download progress" />
      <ProgressBar
        value={1 - value}
        color="#e8590c"
        trackColor="#ffe8cc"
        style={{ width: 240, height: 6 }}
        accessibilityLabel="Remaining progress"
      />
      <Pressable
        style={styles.pressable}
        accessibilityLabel="Advance progress"
        onPress={() => setStep((current) => current + 1)}
      >
        <Text style={styles.buttonLabel}>{`Advance (${Math.round(
          Math.min(value, 1) * 100,
        )}%)`}</Text>
      </Pressable>
    </Card>
  );
}
