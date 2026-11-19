import type { ReactNode } from "react";
import { Tabs, Text, TextInput } from "tansy";
import { accents, Card, useStyles } from "../kit.js";

export function TabsSection(): ReactNode {
  const styles = useStyles();
  return (
    <Card number={33} title="Tabs" accent={accents.controls}>
      <Text style={styles.caption}>
        Switch tabs with Left and Right. The draft stays mounted while hidden.
      </Text>
      <Tabs
        accessibilityLabel="Document tabs"
        style={{ gap: 6 }}
        items={[
          {
            key: "draft",
            title: "Draft",
            children: (
              <TextInput
                defaultValue="This draft survives tab switches"
                accessibilityLabel="Tabs draft"
                style={styles.field}
                focusStyle={styles.fieldFocus}
              />
            ),
          },
          {
            key: "preview",
            title: "Preview",
            children: <Text>Preview your document here.</Text>,
          },
          {
            key: "settings",
            title: "Settings",
            children: <Text>Document settings.</Text>,
          },
        ]}
      />
    </Card>
  );
}
