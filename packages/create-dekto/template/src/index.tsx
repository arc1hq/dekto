import {
  Button,
  Checkbox,
  render,
  ScrollView,
  type ScrollViewHandle,
  StyleSheet,
  Text,
  TextInput,
  View,
  type ViewHandle,
} from "@dekto/core";
import { useRef, useState } from "react";

interface Task {
  id: number;
  title: string;
  done: boolean;
}

const FIRST_TASKS: Task[] = [
  { id: 1, title: "Create a Dekto app", done: true },
  { id: 2, title: "Change something in src/index.tsx and save", done: false },
  { id: 3, title: "Switch the Mac to Dark and back", done: false },
  { id: 4, title: "Make it yours", done: false },
];

function App() {
  const [tasks, setTasks] = useState(FIRST_TASKS);
  const [title, setTitle] = useState("");
  const list = useRef<ScrollViewHandle>(null);
  const field = useRef<ViewHandle>(null);
  const done = tasks.filter((task) => task.done).length;
  const progress = tasks.length === 0 ? 0 : done / tasks.length;

  function add() {
    const trimmed = title.trim();
    if (trimmed === "") return;
    setTasks([...tasks, { id: Date.now(), title: trimmed, done: false }]);
    setTitle("");
    list.current?.scrollToEnd({ animated: true });
    field.current?.focus();
  }

  function toggle(id: number) {
    setTasks(
      tasks.map((task) =>
        task.id === id ? { ...task, done: !task.done } : task,
      ),
    );
  }

  return (
    <View style={styles.page}>
      <View style={styles.header}>
        <Text style={styles.heading}>Welcome to Dekto</Text>
        <Text style={styles.secondary}>
          {done} of {tasks.length} done
        </Text>
      </View>
      <View style={styles.track}>
        <View style={[styles.bar, { width: `${progress * 100}%` }]} />
      </View>
      <ScrollView ref={list} style={styles.scroll}>
        <View style={styles.card}>
          {tasks.map((task, index) => (
            <View key={task.id} style={[styles.row, index > 0 && styles.line]}>
              <Checkbox value={task.done} onValueChange={() => toggle(task.id)}>
                <Text style={[styles.task, task.done && styles.finished]}>
                  {task.title}
                </Text>
              </Checkbox>
            </View>
          ))}
        </View>
      </ScrollView>
      <View style={styles.form}>
        <TextInput
          ref={field}
          style={styles.field}
          autoFocus
          placeholder="Add a task"
          value={title}
          onChangeText={setTitle}
          onSubmit={add}
        />
        <Button
          title="Add"
          variant="accent"
          disabled={title.trim() === ""}
          onPress={add}
        />
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1, padding: 24, paddingTop: 48, gap: 14 },
  header: {
    flexDirection: "row",
    alignItems: "flex-end",
    justifyContent: "space-between",
  },
  heading: { fontSize: 24, fontWeight: "bold" },
  secondary: { color: "secondaryLabel", fontSize: 13 },
  track: { height: 4, borderRadius: 2, backgroundColor: "fill" },
  bar: {
    height: 4,
    borderRadius: 2,
    backgroundColor: "accent",
    transitionDuration: 200,
  },
  scroll: { flex: 1 },
  card: {
    borderRadius: 10,
    borderWidth: 1,
    borderColor: "separator",
    backgroundColor: { light: "#ffffff", dark: "#282828" },
  },
  row: { paddingHorizontal: 14, paddingVertical: 11 },
  line: { borderTopWidth: 1, borderColor: "separator" },
  task: { flexShrink: 1, minWidth: 0 },
  finished: { color: "secondaryLabel", textDecorationLine: "line-through" },
  form: { flexDirection: "row", alignItems: "center", gap: 8 },
  field: { flex: 1, minWidth: 0 },
});

render(<App />);
