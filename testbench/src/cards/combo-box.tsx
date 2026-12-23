import { ComboBox, Text } from "@dekto/core";
import { type ReactNode, useState } from "react";
import { accents, Card, counted, useStyles } from "../kit.js";

const comboFruits = [
  "Apple",
  "Apricot",
  "Banana",
  "Blueberry",
  "Cherry",
  "Grape",
  "Kiwi",
  "Mango",
  "Orange",
  "Peach",
];

// 25 × 40 = 1,000 catalogue entries, filtered to at most 200 per keystroke.
const comboShades =
  "Amber Azure Black Blue Bronze Coral Crimson Cyan Gold Gray Green Indigo Ivory Jade Lemon Lilac Lime Navy Olive Pink Plum Red Rose Ruby Teal".split(
    " ",
  );
const comboThings =
  "anchor arrow badge banner basket beacon bell bottle bucket button candle carpet chair clock compass crown cup desk drum feather flag globe hammer helmet kettle key ladder lamp lantern mirror needle pencil pillow ribbon rocket saddle shell shield spoon violin".split(
    " ",
  );
const comboCatalog = comboShades.flatMap((shade) =>
  comboThings.map((thing) => `${shade} ${thing}`),
);
const COMBO_MATCH_LIMIT = 200;

export function ComboBoxSection(): ReactNode {
  const styles = useStyles();
  const [status, setStatus] = useState("none");
  const [plain, setPlain] = useState("none");
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState("none");
  const needle = query.toLowerCase();
  const matches = comboCatalog
    .filter((entry) => entry.toLowerCase().includes(needle))
    .slice(0, COMBO_MATCH_LIMIT);
  return (
    <Card number={41} title="ComboBox" accent={accents.controls}>
      <Text style={styles.caption}>
        Down or the chevron opens the list; Up/Down, Enter, Escape and clicks
        are native. Fruit completes inline, the second field does not; the
        catalogue filters 1,000 entries.
      </Text>
      <ComboBox
        accessibilityLabel="Fruit"
        placeholder="Fruit"
        items={comboFruits}
        completes
        onSelect={(item) => setStatus(`selected ${item}`)}
        onSubmit={(text) => setStatus(`submitted ${text || "nothing"}`)}
        style={{ width: 200 }}
      />
      <Text>{`Fruit: ${status}`}</Text>
      <ComboBox
        accessibilityLabel="Fruit, no completion"
        placeholder="Fruit (completes off)"
        items={comboFruits}
        onSelect={(item) => setPlain(`selected ${item}`)}
        onSubmit={(text) => setPlain(`submitted ${text || "nothing"}`)}
        style={{ width: 200 }}
      />
      <Text>{`No completion: ${plain}`}</Text>
      <ComboBox
        accessibilityLabel="Catalogue"
        placeholder="Search 1,000 entries"
        items={matches}
        value={query}
        openOnType
        onChangeText={setQuery}
        onSelect={(item) => {
          setQuery(item);
          setPicked(item);
        }}
        style={{ width: 240 }}
      />
      <Text>{`Catalogue: ${counted(matches.length, "match", "matches")} · picked ${picked}`}</Text>
    </Card>
  );
}
