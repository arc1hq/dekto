import {
  Appearance,
  ScrollView,
  SegmentedControl,
  SplitView,
  StyleSheet,
  Text,
  Toolbar,
  ToolbarSpacer,
  useMenuBar,
  View,
  type ViewHandle,
} from "@dekto/core";
import { type ReactNode, useRef, useState } from "react";
import { Sidebar } from "./sidebar.js";
import { GROUPS } from "./topics.js";

const SCHEMES = ["System", "Light", "Dark"] as const;
const TOPICS = GROUPS.flatMap((group) => group.topics);

const styles = StyleSheet.create({
  window: { flex: 1 },
  toolbar: { borderBottomWidth: 1, borderColor: "separator" },
  name: { fontSize: 15, fontWeight: "bold" },
  scheme: { width: 192 },
  split: { flex: 1, minHeight: 0 },
  detail: { flex: 1, backgroundColor: "controlBackground" },
});

/** The gallery: topics in a sidebar, one topic at a time beside it. */
export function App(props: { readonly initialTopic?: string }): ReactNode {
  const [topic, setTopic] = useState(props.initialTopic ?? "buttons");
  const [query, setQuery] = useState("");
  const [scheme, setScheme] = useState(0);
  const search = useRef<ViewHandle>(null);

  useMenuBar({
    menus: [
      "edit",
      {
        label: "View",
        items: [
          {
            label: "Find Topic",
            shortcut: "cmd+f",
            onSelect: () => search.current?.focus(),
          },
        ],
      },
      "window",
    ],
  });

  const shown = TOPICS.find((candidate) => candidate.key === topic);
  const Page = shown?.Page;
  return (
    <View style={styles.window}>
      <Toolbar accessibilityLabel="Gallery toolbar" style={styles.toolbar}>
        <Text style={styles.name}>Gallery</Text>
        <ToolbarSpacer flexible />
        <SegmentedControl
          style={styles.scheme}
          accessibilityLabel="Appearance"
          values={SCHEMES}
          selectedIndex={scheme}
          onValueChange={(value, index) => {
            setScheme(index);
            Appearance.setColorScheme(
              value === "System"
                ? "unspecified"
                : value === "Light"
                  ? "light"
                  : "dark",
            );
          }}
        />
      </Toolbar>
      <SplitView style={styles.split}>
        <SplitView.Pane
          id="sidebar"
          defaultSize={216}
          minSize={180}
          maxSize={320}
          holdingPriority={260}
        >
          <Sidebar
            query={query}
            onQuery={setQuery}
            selected={topic}
            onSelect={setTopic}
            searchRef={search}
          />
        </SplitView.Pane>
        <SplitView.Pane id="detail" minSize={400} style={styles.detail}>
          <ScrollView key={topic} style={styles.detail}>
            {Page && <Page />}
          </ScrollView>
        </SplitView.Pane>
      </SplitView>
    </View>
  );
}
