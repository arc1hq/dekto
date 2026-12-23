import {
  Checkbox,
  RadioGroup,
  StyleSheet,
  Switch,
  Text,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  list: { gap: 8 },
  nested: { gap: 8, paddingLeft: 24 },
  note: { color: "secondaryLabel", fontSize: 12 },
});

const ALERTS = ["Messages", "Calendar", "Reminders"] as const;

function NotificationChoices(): ReactNode {
  const [on, setOn] = useState<readonly string[]>(["Messages"]);
  const all =
    on.length === ALERTS.length ? true : on.length === 0 ? false : "mixed";
  return (
    <View style={styles.list}>
      <Checkbox
        value={all}
        onValueChange={(value) => setOn(value ? ALERTS : [])}
      >
        Allow notifications
      </Checkbox>
      <View style={styles.nested}>
        {ALERTS.map((name) => (
          <Checkbox
            key={name}
            value={on.includes(name)}
            onValueChange={(value) =>
              setOn(
                value ? [...on, name] : on.filter((other) => other !== name),
              )
            }
          >
            {name}
          </Checkbox>
        ))}
      </View>
    </View>
  );
}

function SharingSettings(): ReactNode {
  const [sharing, setSharing] = useState(true);
  const [access, setAccess] = useState("everyone");
  return (
    <>
      <Row label="File Sharing:">
        <Switch
          value={sharing}
          onValueChange={setSharing}
          accessibilityLabel="File Sharing"
        />
        <Text style={styles.note}>{sharing ? "On" : "Off"}</Text>
      </Row>
      <Row label="Allow access for:">
        <RadioGroup
          value={access}
          onValueChange={setAccess}
          enabled={sharing}
          accessibilityLabel="Allow access for"
        >
          <RadioGroup.Item value="everyone" label="All users of this Mac" />
          <RadioGroup.Item value="admins" label="Only administrators" />
          <RadioGroup.Item value="me" label="Only me" />
        </RadioGroup>
      </Row>
      <Row>
        <Checkbox value disabled>
          Share over the internet (needs an account)
        </Checkbox>
      </Row>
    </>
  );
}

export function Toggles(): ReactNode {
  return (
    <Page
      title="Checkboxes & switches"
      summary="A checkbox or a switch turns one thing on or off; radio buttons pick one of a few."
    >
      <Example title="A checkbox for a group, mixed when some are on">
        <NotificationChoices />
      </Example>
      <Example title="A switch, radio buttons and a disabled checkbox">
        <SharingSettings />
      </Example>
    </Page>
  );
}
