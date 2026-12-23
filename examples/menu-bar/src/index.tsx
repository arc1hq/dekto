import {
  Alert,
  Button,
  render,
  StatusItem,
  Stepper,
  Storage,
  StyleSheet,
  Text,
  View,
} from "@dekto/core";
import { useEffect, useState } from "react";

// A focus timer that lives in the menu bar. `"menuBarApp": true` in package.json keeps it
// out of the Dock and starts it with its window hidden. Closing the window only hides it,
// so the component below stays mounted and the timer runs on.

const MOST_MINUTES = 120;

const styles = StyleSheet.create({
  window: { flex: 1, alignItems: "center", justifyContent: "center", gap: 14 },
  time: { fontSize: 36, fontWeight: "bold" },
  row: { flexDirection: "row", alignItems: "center", gap: 8 },
  text: { fontSize: 13 },
});

/** The length the last run stored, or 25 when there is none or it is not a length. */
function storedMinutes() {
  const stored = Number(Storage.getItem("minutes") ?? 25);
  const valid =
    Number.isInteger(stored) && stored >= 1 && stored <= MOST_MINUTES;
  return valid ? stored : 25;
}

/** `seconds` as minutes and seconds, such as 4:05. */
function clock(seconds: number) {
  const rest = String(seconds % 60).padStart(2, "0");
  return `${Math.floor(seconds / 60)}:${rest}`;
}

/** Tells the person, and resolves when they have answered. The alert shows the window. */
async function ring() {
  try {
    await Alert.show("Time is up", "Take a break.");
  } catch (error) {
    console.error("The alert did not show", error);
  }
}

function App() {
  const [minutes, setMinutes] = useState(storedMinutes);
  // When the running timer ends, as Date.now() counts, or null while none runs.
  const [end, setEnd] = useState<number | null>(null);
  const [seconds, setSeconds] = useState(0);
  const [ringing, setRinging] = useState(false);

  useEffect(() => {
    if (end === null) return;
    const timer = setInterval(() => {
      // Read from the clock: no tick comes while the Mac sleeps.
      const left = Math.ceil((end - Date.now()) / 1000);
      if (left > 0) return setSeconds(left);
      setEnd(null);
      setRinging(true);
      void ring().then(() => setRinging(false));
    }, 1000);
    return () => clearInterval(timer);
  }, [end]);

  const running = end !== null;
  const command = running ? "Stop" : "Start";
  const toggle = () => {
    setSeconds(minutes * 60);
    setEnd(running ? null : Date.now() + minutes * 60_000);
  };

  return (
    <View style={styles.window}>
      <StatusItem
        icon={{ symbol: "timer" }}
        title={running ? clock(seconds) : ""}
        tooltip="Focus Timer"
        accessibilityLabel="Focus Timer"
        menu={[
          { label: command, disabled: ringing, onSelect: toggle },
          { type: "separator" },
          { role: "open" },
          { role: "quit" },
        ]}
      />
      <Text style={styles.time}>{clock(running ? seconds : minutes * 60)}</Text>
      <View style={styles.row}>
        <Text style={styles.text}>{`Length: ${minutes} min`}</Text>
        <Stepper
          value={minutes}
          minimumValue={1}
          maximumValue={MOST_MINUTES}
          wraps={false}
          accessibilityLabel="Length in minutes"
          onValueChange={(next) => {
            setMinutes(next);
            Storage.setItem("minutes", String(next));
          }}
        />
      </View>
      <Button
        title={command}
        variant="accent"
        disabled={ringing}
        onPress={toggle}
      />
    </View>
  );
}

render(<App />);
