import {
  Appearance,
  SegmentedControl,
  Text,
  useColorScheme,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

const choices = ["System", "Light", "Dark"] as const;

const schemes = ["unspecified", "light", "dark"] as const;

/**
 * The app's own appearance, as a Settings → Appearance choice: a desk check can look at
 * Dark without changing the system. The choice lasts until the next reload.
 */
export function AppearanceSection(): ReactNode {
  const styles = useStyles();
  const scheme = useColorScheme();
  const [choice, setChoice] = useState(0);
  return (
    <Card number={43} title="Appearance" accent={accents.controls}>
      <SegmentedControl
        accessibilityLabel="Appearance"
        values={[...choices]}
        selectedIndex={choice}
        onValueChange={(_value, index) => {
          setChoice(index);
          Appearance.setColorScheme(schemes[index] ?? "unspecified");
        }}
      />
      <Text style={styles.caption}>
        {`Chosen: ${choices[choice] ?? "System"} · Effective: ${scheme ?? "unknown"}`}
      </Text>
    </Card>
  );
}
