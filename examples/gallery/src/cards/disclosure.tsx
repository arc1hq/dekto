import { DisclosureGroup, Text, TextInput } from "@dekto/core";
import type { ReactNode } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function DisclosureSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={32} title="Disclosure" accent={accents.controls}>
      <Text style={styles.caption}>
        Type a draft, then collapse and expand Details: the field keeps its
        text. Tab to the header and use Space or Enter to toggle it.
      </Text>
      <DisclosureGroup title={<Text>Details</Text>} defaultExpanded>
        <TextInput
          defaultValue="This draft survives collapse"
          accessibilityLabel="Disclosure draft"
          style={styles.field}
          focusStyle={styles.fieldFocus}
        />
      </DisclosureGroup>
      <DisclosureGroup title={<Text>Unavailable options</Text>} disabled>
        <Text>These options are currently unavailable.</Text>
      </DisclosureGroup>
    </Card>
  );
}
