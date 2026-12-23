import { Checkbox, Slider, Switch, Text } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function ControlsSection(): ReactNode {
  const styles = useStyles();
  const [remember, setRemember] = useState<boolean | "mixed">("mixed");
  const [wifi, setWifi] = useState(false);
  const [volume, setVolume] = useState(50);
  return (
    <Card number={14} title="Checkbox and Switch" accent={accents.controls}>
      <Text style={styles.caption}>
        The state is app state. Space or Enter toggles a focused Checkbox or
        Switch; the arrow keys move a focused Slider.
      </Text>
      <Checkbox value={remember} onValueChange={setRemember}>
        <Text style={{ fontSize: 13 }}>Remember me (starts mixed)</Text>
      </Checkbox>
      <Switch value={wifi} onValueChange={setWifi}>
        <Text style={{ fontSize: 13 }}>{`Wi-Fi ${wifi ? "on" : "off"}`}</Text>
      </Switch>
      <Text style={styles.caption}>{`Controlled Slider: ${volume}`}</Text>
      <Slider
        value={volume}
        maximumValue={100}
        step={1}
        onValueChange={setVolume}
        accessibilityLabel="Volume"
        minimumTrackTintColor="#2563eb"
        style={{ width: 220 }}
      />
    </Card>
  );
}
