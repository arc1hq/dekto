import { SearchField, Text } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, counted } from "../kit.js";

const searchNames = [
  "Ada",
  "Alan",
  "Alice",
  "Barbara",
  "Charles",
  "Claude",
  "Donald",
  "Dorothy",
  "Edith",
  "Edsger",
  "Evelyn",
  "Frances",
  "George",
  "Grace",
  "Hedy",
  "Jean",
  "Joan",
  "John",
  "Karen",
  "Katherine",
  "Ken",
  "Leslie",
  "Linus",
  "Margaret",
  "Mary",
  "Niklaus",
  "Radia",
  "Sophie",
  "Tim",
  "Vint",
];

export function SearchSection(): ReactNode {
  const [query, setQuery] = useState("");
  const [submitted, setSubmitted] = useState("");
  const [clears, setClears] = useState(0);
  const matches = searchNames.filter((name) =>
    name.toLowerCase().includes(query.toLowerCase()),
  );
  return (
    <Card number={35} title="Search" accent={accents.controls}>
      <SearchField
        accessibilityLabel="Search names"
        value={query}
        onChangeText={setQuery}
        onSubmit={setSubmitted}
        onClear={() => setClears((count) => count + 1)}
      />
      <Text>{`Submitted: ${submitted || "none"} · Clears: ${clears}`}</Text>
      <Text>{`${counted(matches.length, "match", "matches")}: ${matches.join(", ")}`}</Text>
    </Card>
  );
}
