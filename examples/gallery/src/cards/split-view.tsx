import {
  Button as NativeButton,
  type SplitPaneState,
  SplitView,
  type SplitViewHandle,
  Text,
} from "@dekto/core";
import { type ReactNode, useRef, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";

export function SplitViewSection(): ReactNode {
  const styles = useStyles();
  const split = useRef<SplitViewHandle>(null);
  const [panes, setPanes] = useState<Record<string, SplitPaneState>>({});
  const [inner, setInner] = useState<Record<string, SplitPaneState>>({});
  const [collapsed, setCollapsed] = useState(false);
  const status = (states: Record<string, SplitPaneState>) =>
    Object.entries(states)
      .map(
        ([id, state]) =>
          `${id}: ${Math.round(state.size)} pt${state.collapsed ? " (collapsed)" : ""}`,
      )
      .join(" · ") || "Drag a divider to report pane sizes";
  return (
    <Card number={36} title="SplitView" accent={accents.controls}>
      <NativeButton
        title="Toggle sidebar"
        onPress={() => split.current?.togglePane("sidebar")}
      />
      <Text>{`Sidebar collapsed: ${collapsed}`}</Text>
      <Text style={styles.caption}>{status(panes)}</Text>
      <SplitView
        ref={split}
        style={{ height: 240 }}
        onPanesChange={(next) => {
          setPanes(next);
          if (next.sidebar) setCollapsed(next.sidebar.collapsed);
        }}
      >
        <SplitView.Pane
          id="sidebar"
          defaultSize={90}
          minSize={60}
          maxSize={140}
          holdingPriority={260}
          collapsible
          onCollapsedChange={setCollapsed}
        >
          <Text>Sidebar</Text>
          <Text style={styles.caption}>Drag to collapse</Text>
        </SplitView.Pane>
        <SplitView.Pane id="content" minSize={90}>
          <SplitView
            direction="column"
            style={{ flexGrow: 1 }}
            onPanesChange={setInner}
          >
            <SplitView.Pane id="editor" minSize={40} defaultSize={140}>
              <Text>Content editor</Text>
            </SplitView.Pane>
            <SplitView.Pane id="console" minSize={40}>
              <Text>Console</Text>
            </SplitView.Pane>
          </SplitView>
        </SplitView.Pane>
        <SplitView.Pane
          id="inspector"
          defaultSize={75}
          minSize={50}
          maxSize={120}
          holdingPriority={270}
        >
          {/* At the pane's least 50 pt it would break inside the word. */}
          <Text numberOfLines={1}>Inspector</Text>
        </SplitView.Pane>
      </SplitView>
      <Text style={styles.caption}>{status(inner)}</Text>
    </Card>
  );
}
