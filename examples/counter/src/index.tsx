import { render, Storage, StyleSheet, Text, View } from "@dekto/core";
import { useState } from "react";

const styles = StyleSheet.create({
  container: { padding: 24, gap: 16, alignItems: "center" },
  count: { fontSize: 32, fontWeight: "bold" },
  button: {
    paddingHorizontal: 20,
    paddingVertical: 12,
    backgroundColor: "#4169e1",
    borderRadius: 8,
  },
  label: { color: "#fff", fontSize: 16 },
});
/** The count the last run stored, or 0 when there is none or it is not a count. */
function storedCount() {
  const stored = Number(Storage.getItem("count") ?? 0);
  return Number.isSafeInteger(stored) ? stored : 0;
}
function App() {
  const [count, setCount] = useState(storedCount);
  return (
    <View style={styles.container}>
      <Text style={styles.count}>{count}</Text>
      <View
        style={styles.button}
        onPress={() => {
          const next = count + 1;
          setCount(next);
          Storage.setItem("count", String(next));
        }}
      >
        <Text style={styles.label}>Increment</Text>
      </View>
    </View>
  );
}
render(<App />);
