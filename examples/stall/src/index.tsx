import { render, StyleSheet, Text, View } from "@dekto/core";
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
function App() {
  const [count, setCount] = useState(0);
  return (
    <View style={styles.container}>
      <Text style={styles.count}>{count}</Text>
      <View
        style={styles.button}
        onPress={() => setCount((value) => value + 1)}
      >
        <Text style={styles.label}>Increment</Text>
      </View>
      <View
        style={styles.button}
        onPress={() => {
          const end = performance.now() + 3000;
          while (performance.now() < end) {
            /* Deliberately occupy only the JS thread. */
          }
          setCount((value) => value + 1);
        }}
      >
        <Text style={styles.label}>Block JS for 3 seconds</Text>
      </View>
    </View>
  );
}
render(<App />);
