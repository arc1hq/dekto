import {
  Button,
  NativeModules,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { useEffect, useState } from "react";

// The app's own runner (native/) registers `greeting` and `ticker`. The stock runner has
// neither, so every part of the window says what is missing instead of calling. Their
// types come from native-modules.d.ts, which `dekto dev` writes from the runner, so `tsc`
// checks each call's function name, arguments and result.

const styles = StyleSheet.create({
  container: { padding: 24, gap: 12, alignItems: "flex-start" },
  heading: { fontSize: 24, fontWeight: "bold" },
  section: { fontSize: 16, fontWeight: "bold", marginTop: 8 },
  row: { flexDirection: "row", gap: 8, alignItems: "center" },
  field: {
    width: 220,
    fontSize: 13,
    padding: 6,
    borderWidth: 1,
    borderColor: "#c9c2b2",
    borderRadius: 6,
  },
  line: { fontSize: 14 },
  failure: { fontSize: 14, color: "#c92a2a" },
});

/**
 * What a rejected call says: its code, the module's own reason if any, and its message
 * unless that only repeats the code.
 */
function failure(call: string, error: unknown): string {
  if (typeof error !== "object" || error === null || !("code" in error))
    return `${call} failed: ${String(error)}`;
  const code = String(error.code);
  const reason =
    "reason" in error && typeof error.reason === "string"
      ? `, reason ${error.reason}`
      : "";
  const message = "message" in error ? String(error.message) : "";
  const said =
    message === "" || message === `native module: ${code}`
      ? ""
      : `: ${message}`;
  return `${call} failed with ${code}${reason}${said}`;
}

/** A line under a control: what the last call gave, or why it failed. */
interface Outcome {
  readonly text: string;
  readonly failed: boolean;
}

function OutcomeLine({ outcome }: { readonly outcome: Outcome | null }) {
  if (outcome === null) return null;
  return (
    <Text style={outcome.failed ? styles.failure : styles.line}>
      {outcome.text}
    </Text>
  );
}

const missing = (name: string): Outcome => ({
  text: `This runner has no ${name} module: run the example with dekto dev in examples/native, which builds the app's own runner.`,
  failed: true,
});

/** A call: `greeting.hello(name)` from a text field, its result or its error. */
function Greeting() {
  const greeting = NativeModules.get("greeting");
  const [name, setName] = useState("Ada");
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const greet = async () => {
    if (greeting === null) return setOutcome(missing("greeting"));
    try {
      const text = await greeting.call("hello", name);
      setOutcome({ text: `greeting.hello: ${text}`, failed: false });
    } catch (error) {
      setOutcome({ text: failure("greeting.hello", error), failed: true });
    }
  };
  return (
    <>
      <Text style={styles.section}>A call</Text>
      <Text style={styles.line}>
        Greet a name. A blank name is the module's own error.
      </Text>
      <View style={styles.row}>
        <TextInput
          accessibilityLabel="Name"
          placeholder="Name"
          value={name}
          onChangeText={setName}
          onSubmit={greet}
          style={styles.field}
        />
        <Button title="Greet" onPress={greet} />
      </View>
      <OutcomeLine outcome={outcome} />
    </>
  );
}

/** Events: the ticker's thread emits `tick` with a count once a second while it runs. */
function Ticker() {
  const ticker = NativeModules.get("ticker");
  const [running, setRunning] = useState(false);
  const [ticks, setTicks] = useState(0);
  const [outcome, setOutcome] = useState<Outcome | null>(
    ticker === null ? missing("ticker") : null,
  );
  useEffect(() => {
    if (ticker === null) return;
    // The module outlives a reload of the bundle, so its thread may already tick.
    ticker
      .call("running")
      .then(setRunning, (error: unknown) =>
        setOutcome({ text: failure("ticker.running", error), failed: true }),
      );
    return ticker.addListener("tick", setTicks);
  }, [ticker]);
  const toggle = async () => {
    if (ticker === null) return;
    const action = running ? "stop" : "start";
    try {
      await ticker.call(action);
      setRunning(!running);
      if (action === "start") setTicks(0);
      setOutcome(null);
    } catch (error) {
      setOutcome({ text: failure(`ticker.${action}`, error), failed: true });
    }
  };
  return (
    <>
      <Text style={styles.section}>Events</Text>
      <View style={styles.row}>
        <Button
          title={running ? "Stop ticker" : "Start ticker"}
          disabled={ticker === null}
          onPress={toggle}
        />
        <Text style={styles.line}>{`Ticks: ${ticks}`}</Text>
      </View>
      <OutcomeLine outcome={outcome} />
    </>
  );
}

/** A panic: `greeting.crash()` panics in Rust, and the module takes no more calls. */
function Panic() {
  const greeting = NativeModules.get("greeting");
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const crash = async () => {
    if (greeting === null) return setOutcome(missing("greeting"));
    try {
      await greeting.call("crash");
      setOutcome({ text: "greeting.crash returned", failed: false });
    } catch (error) {
      setOutcome({ text: failure("greeting.crash", error), failed: true });
    }
  };
  return (
    <>
      <Text style={styles.section}>A panic</Text>
      <Text style={styles.line}>
        After it, every call to greeting fails, and the ticker goes on.
      </Text>
      <Button title="Panic in greeting" onPress={crash} />
      <OutcomeLine outcome={outcome} />
    </>
  );
}

/** One window: a call, events and a panic, each through `NativeModules`. */
export function App() {
  return (
    <View style={styles.container}>
      <Text style={styles.heading}>Native modules</Text>
      <Greeting />
      <Ticker />
      <Panic />
    </View>
  );
}
