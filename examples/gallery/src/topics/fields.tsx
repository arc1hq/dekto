import {
  ComboBox,
  SearchField,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page, Row } from "../kit.js";

const styles = StyleSheet.create({
  field: { flex: 1 },
  short: { width: 200 },
  notes: { flex: 1, height: 72 },
  hint: { flexShrink: 1, minWidth: 0, fontSize: 12, color: "secondaryLabel" },
  error: { flexShrink: 1, minWidth: 0, fontSize: 12, color: "destructive" },
  results: { gap: 4 },
  result: { color: "secondaryLabel" },
});

function Account(): ReactNode {
  const [name, setName] = useState("Robin Ahmed");
  const [email, setEmail] = useState("robin@example");
  const [password, setPassword] = useState("");
  const [about, setAbout] = useState("");
  const valid = /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email);
  return (
    <>
      <Row label="Full name:">
        <TextInput
          style={styles.field}
          accessibilityLabel="Full name"
          value={name}
          onChangeText={setName}
        />
      </Row>
      <Row label="Email:">
        <TextInput
          style={styles.field}
          accessibilityLabel="Email"
          value={email}
          onChangeText={setEmail}
        />
      </Row>
      {!valid && (
        <Row>
          <Text style={styles.error}>
            Enter an address like name@example.com.
          </Text>
        </Row>
      )}
      <Row label="Password:">
        <TextInput
          style={styles.short}
          secureTextEntry
          accessibilityLabel="Password"
          placeholder="At least 8 characters"
          value={password}
          onChangeText={setPassword}
        />
      </Row>
      <Row label="About you:">
        <TextInput
          multiline
          style={styles.notes}
          accessibilityLabel="About you"
          placeholder="A line or two for your profile"
          value={about}
          onChangeText={setAbout}
        />
      </Row>
    </>
  );
}

const CITIES = ["Amsterdam", "Athens", "Barcelona", "Berlin", "Lisbon", "Oslo"];

function Destination(): ReactNode {
  const [city, setCity] = useState("");
  return (
    <Row label="Travelling to:">
      <ComboBox
        style={styles.short}
        accessibilityLabel="Travelling to"
        placeholder="City"
        items={CITIES}
        value={city}
        onChangeText={setCity}
        completes
      />
      <Text style={styles.hint}>Type or pick one</Text>
    </Row>
  );
}

const RECIPES = ["Tomato soup", "Lemon tart", "Green curry", "Lentil stew"];

function RecipeSearch(): ReactNode {
  const [query, setQuery] = useState("");
  const found = RECIPES.filter((recipe) =>
    recipe.toLowerCase().includes(query.toLowerCase()),
  );
  return (
    <View style={styles.results}>
      <SearchField
        style={styles.short}
        accessibilityLabel="Search recipes"
        placeholder="Search recipes"
        value={query}
        onChangeText={setQuery}
      />
      {found.map((recipe) => (
        <Text key={recipe} style={styles.result}>
          {recipe}
        </Text>
      ))}
    </View>
  );
}

export function Fields(): ReactNode {
  return (
    <Page
      title="Text fields"
      summary="A text field draws the Mac’s frame and focus ring by itself. Give it a size and a label, and say what went wrong next to it."
    >
      <Example title="An account form">
        <Account />
      </Example>
      <Example title="A field with suggestions">
        <Destination />
      </Example>
      <Example title="A search field">
        <RecipeSearch />
      </Example>
    </Page>
  );
}
