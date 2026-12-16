import {
  createContext,
  createElement,
  type ReactNode,
  type Ref,
  useContext,
  useEffect,
  useImperativeHandle,
  useInsertionEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import { MAX_SPLIT_THICKNESS, type Split, type SplitPane } from "./protocol.js";
import type {
  HostProps,
  SplitPaneCommand,
  SplitPaneHandle,
  SplitPaneState,
} from "./shadow-tree.js";
import {
  type ColorValue,
  MAX_LAYOUT_POINTS,
  resolvedColor,
  type StyleInput,
  StyleSheet,
  type ViewStyle,
} from "./style.js";

export type { SplitPaneState } from "./shadow-tree.js";

/** Commands a SplitView's panes by `id`; each call is one request in the next batch. */
export interface SplitViewHandle {
  /**
   * Sets the pane's own size in points; native clamps it to the pane's range at layout.
   * Where there is no room for it yet, the pane takes it once there is.
   */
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
  /**
   * One colour, a `ColorPair` or a `SystemColor`; defaults to a 15% line, black in Light
   * and white in Dark.
   */
  dividerColor?: ColorValue;
  /**
   * Called for each native snapshot with every pane keyed by `id`. `active` is true
   * during a divider drag and false on its final snapshot: persist sizes then. The
   * sizes are the panes' own: not called when the window only squeezes or stretches
   * them. For the size a pane is drawn at, put `onLayout` on a View that fills it.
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
  /**
   * Initial size in points; read on mount only. Unsized panes share what is left. The
   * pane keeps it as its own size while a window without room for it draws it smaller.
   */
  defaultSize?: number;
  /** Points, default 0. */
  minSize?: number;
  /** Points, at least `minSize`; absent means unbounded. */
  maxSize?: number;
  /**
   * Integer `1..=999`, default 250: lower priorities absorb resizes first, and get
   * their own size back last.
   */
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
   * reported or commanded. Registers native snapshot interest through context;
   * subscription changes take effect in the next React commit.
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
  readonly interests: Set<SplitPaneHandle>;
  readonly interestChanged: (interested: boolean) => void;
}

interface SplitContext {
  registry: Registry;
  direction: "row" | "column";
}

const SplitViewContext = createContext<SplitContext | null>(null);

const styles = StyleSheet.create({
  clip: { overflow: "hidden" },
});

const DEFAULT_PRIORITY = 250;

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

/**
 * Package-internal: a SplitView with explicit divider rules, for Table's header. Not
 * exported from the package entry, so `SplitViewProps` stays the public surface.
 */
export interface RuledSplitViewProps extends SplitViewProps {
  /** `"last"` trades the pane before a dragged divider with the last pane. */
  drag: "adjacent" | "last";
  /** Points removed from both cross-axis ends of each painted divider. */
  dividerInset: number;
}

function SplitView(props: SplitViewProps): ReactNode {
  return useSplitView(props, "adjacent", 0);
}

/** See `RuledSplitViewProps`. */
export function RuledSplitView(props: RuledSplitViewProps): ReactNode {
  return useSplitView(props, props.drag, props.dividerInset);
}

function useSplitView(
  props: SplitViewProps,
  drag: "adjacent" | "last",
  dividerInset: number,
): ReactNode {
  const inset = points(dividerInset, "dividerInset") ?? 0;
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
  const [paneInterest, interestChanged] = useState(false);
  const [registry] = useState<Registry>(() => ({
    panes: new Map(),
    pending: new Map(),
    dispatch: null,
    interests: new Set(),
    interestChanged,
  }));
  const subscribed = props.onPanesChange !== undefined || paneInterest;
  // Canonical: fields equal to the wire defaults are omitted.
  const split: Split = {};
  if (direction === "column") split.direction = "column";
  if (thickness !== undefined && thickness !== 1)
    split.thickness = thickness === 0 ? 0 : thickness;
  if (props.dividerColor !== undefined)
    split.divider_color = resolvedColor(
      props.dividerColor,
      "SplitView",
      "dividerColor",
    );
  if (subscribed) split.split_change = true;
  if (drag !== "adjacent") split.drag = drag;
  if (inset !== 0) split.divider_inset = inset;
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
    () => ({ registry, direction }),
    [registry, direction],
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
  const { registry, direction } = context;
  const interested = props.onCollapsedChange !== undefined;
  // Passive effects schedule a new commit; insertion effects must never set state.
  useEffect(() => {
    if (!interested) return;
    registry.interests.add(handle);
    registry.interestChanged(true);
    return () => {
      registry.interests.delete(handle);
      registry.interestChanged(registry.interests.size > 0);
    };
  }, [registry, handle, interested]);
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
    if (ignored.length > 0) {
      warned.current = true;
      console.warn(
        `SplitView.Pane "${id}": native sizing ignores style ${ignored.join(", ")}; use defaultSize, minSize and maxSize`,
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
