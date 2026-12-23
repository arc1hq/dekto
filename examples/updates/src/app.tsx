import {
  Button,
  StyleSheet,
  Text,
  type UpdateStatus,
  Updates,
  useUpdateStatus,
  View,
} from "@dekto/core";
import { useState } from "react";

/** What makes one release of the app look different from another. */
export interface Release {
  readonly heading: string;
  readonly accent: string;
  /** One line about what this release changed, if anything. */
  readonly news?: string;
}

const styles = StyleSheet.create({
  container: { padding: 24, gap: 12, alignItems: "flex-start" },
  heading: { fontSize: 24, fontWeight: "bold" },
  line: { fontSize: 14 },
  note: { fontSize: 13, opacity: 0.7 },
});

const CHECKS: Record<UpdateStatus["check"], string> = {
  none: "not checked in this launch",
  checking: "checking…",
  installed: "installed a newer package",
  nothing_newer: "nothing newer",
  failed: "the check failed; the runner's [update] lines say why",
};

// `beganOnTrial` is the session's first `running.trial`: a trial's session starts on trial,
// and the session replacing a rejected one starts with `trial: false`.

function checked({ check }: UpdateStatus, beganOnTrial: boolean): string {
  // A trial launch checks no source; an applied trial keeps its launch's check.
  return check === "none" && beganOnTrial
    ? "not checked, because this launch tries a package or has no source"
    : CHECKS[check];
}

/** An install sets `pending` and only an apply clears it, so this replaced its trial. */
function rejection(
  { check, pending }: UpdateStatus,
  beganOnTrial: boolean,
): string | null {
  if (check !== "installed" || pending !== null || beganOnTrial) return null;
  return "The installed package was tried and rejected; the runner's [update] lines say why.";
}

function running({ running }: UpdateStatus): string {
  if (running.kind === "embedded")
    return running.sequence === 0
      ? "a plain bundle, without update settings"
      : `the embedded package ${running.sequence}`;
  const trial = running.trial
    ? ", on trial: it is kept 10 s after it first draws"
    : "";
  return `stored package ${running.sequence}${trial}`;
}

function pending({ pending }: UpdateStatus): string {
  return pending === null
    ? "nothing"
    : `package ${pending}, which the next launch tries`;
}

/** Why an apply would be refused now, or null when one can be asked for. */
function refusal({ running, pending, check }: UpdateStatus): string | null {
  if (running.trial) return "A package on trial cannot apply another.";
  if (check === "checking") return "Wait for the check to end.";
  if (pending === null) return "Nothing is pending.";
  return null;
}

/** The update status of this session and a button that applies the pending package. */
export function App({ release }: { readonly release: Release }) {
  const status = useUpdateStatus();
  const [beganOnTrial] = useState(status.running.trial);
  const [message, setMessage] = useState<string | null>(null);
  const refused = refusal(status);
  const rejected = rejection(status, beganOnTrial);
  const apply = () => {
    try {
      Updates.applyPending();
      setMessage(`Asked to apply package ${status.pending}…`);
    } catch (error) {
      const code =
        error instanceof Error && "code" in error ? ` (${error.code})` : "";
      setMessage(`The update cannot be applied now${code}.`);
    }
  };
  return (
    <View style={styles.container}>
      <Text style={[styles.heading, { color: release.accent }]}>
        {release.heading}
      </Text>
      {release.news === undefined ? null : (
        <Text style={styles.line}>{release.news}</Text>
      )}
      <Text style={styles.line}>{`Running: ${running(status)}`}</Text>
      <Text style={styles.line}>{`Pending: ${pending(status)}`}</Text>
      <Text style={styles.line}>
        {`Update source: ${checked(status, beganOnTrial)}`}
      </Text>
      {rejected === null ? null : <Text style={styles.note}>{rejected}</Text>}
      <Button
        title="Apply update now"
        color={release.accent}
        disabled={refused !== null}
        onPress={apply}
      />
      {refused === null ? null : <Text style={styles.note}>{refused}</Text>}
      {message === null ? null : <Text style={styles.note}>{message}</Text>}
    </View>
  );
}
