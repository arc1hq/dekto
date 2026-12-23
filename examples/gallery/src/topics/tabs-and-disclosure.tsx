import {
  Checkbox,
  DisclosureGroup,
  StyleSheet,
  Switch,
  Tabs,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  panel: { gap: 12, paddingTop: 16 },
  field: { flex: 1 },
  note: { fontSize: 12, color: "secondaryLabel" },
  options: { gap: 8, paddingTop: 8, paddingLeft: 24 },
});

function MailSettings(): ReactNode {
  const [name, setName] = useState("Robin Ahmed");
  const [signature, setSignature] = useState(true);
  return (
    <Tabs
      accessibilityLabel="Mail settings"
      defaultSelectedKey="general"
      items={[
        {
          key: "general",
          title: "General",
          children: (
            <View style={styles.panel}>
              <Row label="Your name:">
                <TextInput
                  style={styles.field}
                  accessibilityLabel="Your name"
                  value={name}
                  onChangeText={setName}
                />
              </Row>
              <Row label="Signature:">
                <Switch
                  value={signature}
                  onValueChange={setSignature}
                  accessibilityLabel="Add a signature"
                />
              </Row>
            </View>
          ),
        },
        {
          key: "accounts",
          title: "Accounts",
          children: (
            <View style={styles.panel}>
              <Row label="iCloud:">
                <Text>robin@example.com</Text>
              </Row>
              <Row label="Work:">
                <Text style={styles.note}>Not signed in</Text>
              </Row>
            </View>
          ),
        },
        {
          key: "junk",
          title: "Junk Mail",
          children: (
            <View style={styles.panel}>
              <Checkbox value>Filter junk mail</Checkbox>
            </View>
          ),
        },
      ]}
    />
  );
}

function ExportDetails(): ReactNode {
  const [metadata, setMetadata] = useState(true);
  const [location, setLocation] = useState(false);
  return (
    <DisclosureGroup title="Advanced options">
      <View style={styles.options}>
        <Checkbox value={metadata} onValueChange={setMetadata}>
          Keep titles and keywords
        </Checkbox>
        <Checkbox value={location} onValueChange={setLocation}>
          Keep where each photo was taken
        </Checkbox>
      </View>
    </DisclosureGroup>
  );
}

export function TabsAndDisclosure(): ReactNode {
  return (
    <Page
      title="Tabs & disclosure"
      summary="Tabs split settings into pages of one window. A disclosure group keeps what most people never change out of sight until they ask for it."
    >
      <Example title="Settings in tabs">
        <MailSettings />
      </Example>
      <Example title="Options shown on request">
        <ExportDetails />
      </Example>
    </Page>
  );
}
