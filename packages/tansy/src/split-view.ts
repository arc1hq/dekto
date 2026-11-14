import {
  Children,
  createContext,
  createElement,
  isValidElement,
  type ReactNode,
  type Ref,
  useContext,
  useImperativeHandle,
  useInsertionEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import { useColorScheme } from "./appearance.js";
import { MAX_SPLIT_THICKNESS, type Split, type SplitPane } from "./protocol.js";
import type {
  HostProps,
  SplitPaneCommand,
  SplitPaneHandle,
  SplitPaneState,
} from "./shadow-tree.js";
import {
  MAX_LAYOUT_POINTS,
  parseColor,
  type StyleInput,
  StyleSheet,
  type ViewStyle,
} from "./style.js";

export type { SplitPaneState } from "./shadow-tree.js";

/** Commands a SplitView's panes by `id`; each call is one request in the next batch. */
export interface SplitViewHandle {
  /** Sets the pane's size in points; native clamps it to the pane's range at layout. */
  setPaneSize(id: string, size: number): void;
  setPaneCollapsed(id: string, collapsed: boolean): void;
  /** Collapses or expands against the last reported or commanded state. */
  togglePane(id: string): void;
}

/** A native split container; its children must be SplitView.Pane elements. */
export interface SplitViewProps {
  /** `"row"` (default) places panes side by side; `"column"` stacks them. */
  direction?: "row" | "column";
  /** Divider thickness in points, `0..=64`; defaults to 1. */
  dividerThickness?: number;
  /** CSS hex colour; defaults to a 15% black or white line by colour scheme. */
  dividerColor?: string;
  /**
   * Called for each native snapshot with every pane keyed by `id`. `active` is true
   * during a divider drag and false on its final snapshot: persist sizes then.
   */
  onPanesChange?: (
    panes: Record<string, SplitPaneState>,
    info: { active: boolean },
  ) => void;
  /** Container style; `overflow` defaults to `"hidden"`. Direction and gap are native. */
  style?: StyleInput<ViewStyle>;
  children?: ReactNode;
  ref?: Ref<SplitViewHandle>;
}

/** One pane. Native owns its live size; JS declares its range and initial state. */
export interface SplitViewPaneProps {
  /** Required, unique among the panes of one SplitView. */
  id: string;
  /** Initial size in points; read on mount only. Unsized panes share what is left. */
  defaultSize?: number;
  /** Points, default 0. */
  minSize?: number;
  /** Points, at least `minSize`; absent means unbounded. */
  maxSize?: number;
  /** Integer `1..=999`, default 250: lower priorities absorb resizes first. */
  holdingPriority?: number;
  /** Lets the user collapse the pane by dragging; commands collapse it regardless. */
  collapsible?: boolean;
  /** Initial collapsed state, read on mount only. Cannot accompany `collapsed`. */
  defaultCollapsed?: boolean;
  /**
   * A command, not a control: a change sends one request unless it equals the last
   * reported state. Native collapses are reported through `onCollapsedChange` and
   * are not reverted when the app ignores them.
   */
  collapsed?: boolean;
  /**
   * Called when native reports a collapsed state different from the last one
   * reported or commanded. Render the Pane as a direct child element of SplitView,
   * which subscribes to native snapshots only when a handler is present.
   */
  onCollapsedChange?: (collapsed: boolean) => void;
  /**
   * Pane style; `overflow` defaults to `"hidden"`. Main-axis sizing (`width` or
   * `height` along the split, their min and max, and `flex`, `flexGrow`,
   * `flexShrink` and `flexBasis`) is ignored: native sizes the pane.
   */
  style?: StyleInput<ViewStyle>;
  children?: ReactNode;
}

/** Shared by one SplitView and its panes; mutated only at commit. */
interface Registry {
  readonly panes: Map<string, SplitPaneHandle>;
  /** Ref commands not yet committed, merged per pane. */
  readonly pending: Map<SplitPaneHandle, SplitPaneCommand>;
  dispatch: (() => void) | null;
}

interface SplitContext {
  registry: Registry;
  direction: "row" | "column";
  subscribed: boolean;
}

const SplitViewContext = createContext<SplitContext | null>(null);

const styles = StyleSheet.create({
  clip: { overflow: "hidden" },
});

const DEFAULT_PRIORITY = 250;

const LIGHT_DIVIDER: [number, number, number, number] = [0, 0, 0, 38];

const DARK_DIVIDER: [number, number, number, number] = [255, 255, 255, 38];

function points(value: unknown, name: string): number | undefined {
  if (value === undefined) return undefined;
  if (typeof value !== "number" || !Number.isFinite(value))
    throw new TypeError(`SplitView ${name} must be a finite number`);
  if (value < 0 || value > MAX_LAYOUT_POINTS)
    throw new RangeError(
      `SplitView ${name} must be from 0 to ${MAX_LAYOUT_POINTS} points`,
    );
  // -0 would otherwise reach the wire as 0 in one field and -0 in a comparison.
  return value === 0 ? 0 : value;
}

function flag(value: unknown, name: string): boolean | undefined {
  if (value !== undefined && typeof value !== "boolean")
    throw new TypeError(`SplitView ${name} must be boolean`);
  return value;
}

function paneId(id: unknown): string {
  if (typeof id !== "string" || id === "")
    throw new TypeError("SplitView.Pane id must be a nonempty string");
  return id;
}

/** Whether a direct child element asks for collapse reports. */
function wantsCollapseReports(children: ReactNode): boolean {
  let wanted = false;
  Children.forEach(children, (child) => {
    if (
      isValidElement<SplitViewPaneProps>(child) &&
      child.type === SplitViewPane &&
      child.props.onCollapsedChange !== undefined
    )
      wanted = true;
  });
  return wanted;
}

function createRegistry(): Registry {
  return { panes: new Map(), pending: new Map(), dispatch: null };
}

function SplitView(props: SplitViewProps): ReactNode {
  const direction = props.direction ?? "row";
  if (direction !== "row" && direction !== "column")
    throw new TypeError('SplitView direction must be "row" or "column"');
  const thickness = props.dividerThickness;
  if (
    thickness !== undefined &&
    (typeof thickness !== "number" ||
      !Number.isFinite(thickness) ||
      thickness < 0 ||
      thickness > MAX_SPLIT_THICKNESS)
  )
    throw new RangeError(
      `SplitView dividerThickness must be from 0 to ${MAX_SPLIT_THICKNESS}`,
    );
  const scheme = useColorScheme();
  const color =
    props.dividerColor === undefined
      ? scheme === "dark"
        ? DARK_DIVIDER
        : LIGHT_DIVIDER
      : parseColor(props.dividerColor, "SplitView", "dividerColor");
  const subscribed =
    props.onPanesChange !== undefined || wantsCollapseReports(props.children);
  // Canonical: fields equal to the wire defaults are omitted.
  const split: Split = {};
  if (direction === "column") split.direction = "column";
  if (thickness !== undefined && thickness !== 1)
    split.thickness = thickness === 0 ? 0 : thickness;
  if (color.some((channel, index) => channel !== LIGHT_DIVIDER[index]))
    split.divider_color = color;
  if (subscribed) split.split_change = true;
  const [registry] = useState(createRegistry);
  useImperativeHandle(props.ref, () => {
    const queue = (id: string, command: SplitPaneCommand) => {
      const handle = registry.panes.get(id);
      if (!handle) {
        if (process.env.NODE_ENV !== "production")
          console.warn(`SplitView: no mounted pane has id "${id}"`);
        return;
      }
      registry.pending.set(handle, {
        ...registry.pending.get(handle),
        ...command,
      });
      registry.dispatch?.();
    };
    return {
      setPaneSize(id, size) {
        const checked = points(size, "pane size");
        if (checked === undefined)
          throw new TypeError("SplitView pane size must be a finite number");
        queue(id, { size: checked });
      },
      setPaneCollapsed(id, collapsed) {
        if (typeof collapsed !== "boolean")
          throw new TypeError("SplitView pane collapsed must be boolean");
        queue(id, { collapsed });
      },
      togglePane(id) {
        const handle = registry.panes.get(id);
        const pending = handle && registry.pending.get(handle)?.collapsed;
        queue(id, { collapsed: !(pending ?? handle?.collapsed ?? false) });
      },
    };
  }, [registry]);
  const context = useMemo(
    () => ({ registry, direction, subscribed }),
    [registry, direction, subscribed],
  );
  const host: HostProps = {
    style: [styles.clip, props.style],
    split,
    children: props.children,
  };
  if (props.onPanesChange) host.onSplitChange = props.onPanesChange;
  return createElement(
    SplitViewContext.Provider,
    { value: context },
    createElement("View", host),
    createElement(SplitCommands, { registry }),
  );
}

/** Forwards committed ref commands; renders no host node, so it is never a pane. */
function SplitCommands({ registry }: { registry: Registry }): ReactNode {
  const [, dispatch] = useReducer((count: number) => count + 1, 0);
  useInsertionEffect(() => {
    registry.dispatch = dispatch;
    for (const [handle, command] of registry.pending) {
      if (command.collapsed !== undefined) handle.collapsed = command.collapsed;
      // A pane destroyed since the call has no binding; its command is dropped.
      handle.binding?.queue(command);
    }
    registry.pending.clear();
  });
  useInsertionEffect(
    () => () => {
      registry.dispatch = null;
      registry.pending.clear();
    },
    [registry],
  );
  return null;
}

const MAIN_AXIS_KEYS = {
  row: ["width", "minWidth", "maxWidth"],
  column: ["height", "minHeight", "maxHeight"],
} as const;

const FLEX_KEYS = ["flex", "flexGrow", "flexShrink", "flexBasis"] as const;

/** Style keys the split's native sizing overrides; development builds only. */
function ignoredSizing(
  style: StyleInput<ViewStyle>,
  direction: "row" | "column",
): string[] {
  const found = new Set<string>();
  const visit = (value: StyleInput<ViewStyle>): void => {
    if (!value) return;
    if (Array.isArray(value)) {
      for (const entry of value) visit(entry);
      return;
    }
    for (const key of [...MAIN_AXIS_KEYS[direction], ...FLEX_KEYS])
      if (Reflect.get(value, key) !== undefined) found.add(key);
  };
  visit(style);
  return [...found];
}

function SplitViewPane(props: SplitViewPaneProps): ReactNode {
  const context = useContext(SplitViewContext);
  if (!context)
    throw new TypeError("SplitView.Pane must be rendered inside a SplitView");
  const id = paneId(props.id);
  const minimum = points(props.minSize, "minSize");
  const maximum = points(props.maxSize, "maxSize");
  if (maximum !== undefined && maximum < (minimum ?? 0))
    throw new RangeError("SplitView maxSize must be at least minSize");
  const priority = props.holdingPriority ?? DEFAULT_PRIORITY;
  if (!Number.isInteger(priority) || priority < 1 || priority > 999)
    throw new RangeError(
      "SplitView holdingPriority must be an integer from 1 to 999",
    );
  const collapsible = flag(props.collapsible, "collapsible");
  const collapsed = flag(props.collapsed, "collapsed");
  const defaultCollapsed = flag(props.defaultCollapsed, "defaultCollapsed");
  if (collapsed !== undefined && defaultCollapsed !== undefined)
    throw new TypeError(
      "SplitView.Pane cannot combine collapsed and defaultCollapsed",
    );
  const defaultSize = points(props.defaultSize, "defaultSize");
  // Native reads the initial state once; later values would be ignored there anyway.
  const [initial] = useState(() => ({
    size: defaultSize,
    collapsed: defaultCollapsed ?? collapsed ?? false,
  }));
  const [handle] = useState<SplitPaneHandle>(() => ({
    id,
    collapsed: initial.collapsed,
    binding: null,
  }));
  const { registry, direction, subscribed } = context;
  useInsertionEffect(() => {
    handle.id = id;
    const existing = registry.panes.get(id);
    if (existing !== undefined && existing !== handle) {
      if (process.env.NODE_ENV !== "production")
        console.warn(`SplitView: duplicate pane id "${id}"`);
      return;
    }
    registry.panes.set(id, handle);
    return () => {
      if (registry.panes.get(id) === handle) registry.panes.delete(id);
    };
  }, [registry, id, handle]);
  const committed = useRef(collapsed);
  useInsertionEffect(() => {
    const previous = committed.current;
    committed.current = collapsed;
    if (
      collapsed === undefined ||
      collapsed === previous ||
      collapsed === handle.collapsed
    )
      return;
    handle.collapsed = collapsed;
    handle.binding?.queue({ collapsed });
  });
  const warned = useRef(false);
  if (process.env.NODE_ENV !== "production" && !warned.current) {
    const ignored = ignoredSizing(props.style, direction);
    if (ignored.length > 0 || (props.onCollapsedChange && !subscribed)) {
      warned.current = true;
      console.warn(
        ignored.length > 0
          ? `SplitView.Pane "${id}": native sizing ignores style ${ignored.join(", ")}; use defaultSize, minSize and maxSize`
          : `SplitView.Pane "${id}": onCollapsedChange needs the Pane to be a direct child element of SplitView, or an onPanesChange handler`,
      );
    }
  }
  // Canonical: fields equal to the wire defaults are omitted.
  const pane: SplitPane = {};
  if (minimum !== undefined && minimum !== 0) pane.min = minimum;
  if (maximum !== undefined) pane.max = maximum;
  if (priority !== DEFAULT_PRIORITY) pane.priority = priority;
  if (collapsible) pane.collapsible = true;
  if (initial.size !== undefined) pane.default_size = initial.size;
  if (initial.collapsed) pane.default_collapsed = true;
  const host: HostProps = {
    style: [styles.clip, props.style],
    splitPane: pane,
    splitPaneHandle: handle,
    children: props.children,
  };
  if (props.onCollapsedChange)
    host.onSplitPaneCollapsedChange = props.onCollapsedChange;
  return createElement("View", host);
}

const SplitViewWithPane: typeof SplitView & { Pane: typeof SplitViewPane } =
  /* @__PURE__ */ Object.assign(SplitView, { Pane: SplitViewPane });

export { SplitViewWithPane as SplitView };
