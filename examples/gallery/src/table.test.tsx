import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "../../../packages/tansy/src/host.js";
import {
  type Batch,
  type Event,
  PROTOCOL_VERSION,
  type Props,
} from "../../../packages/tansy/src/protocol.js";
import { batchSchema } from "../../../packages/tansy/src/protocol.schema.js";
import { enUSLocale } from "../../../packages/tansy/src/locale.test-helper.js";

const compiled = await build({
  entryPoints: [new URL("./index.tsx", import.meta.url).pathname],
  bundle: true,
  write: false,
  format: "iife",
  platform: "neutral",
  target: "es2023",
  jsx: "automatic",
  minify: true,
  define: hostDefines(true),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing gallery bundle");

/** The production gallery in a bare realm whose clock advances on every read. */
function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let clock = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard" as const, height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
    acknowledge() {},
    caught(error) {
      errors.push([error]);
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  const schedule = (callback: () => void) => {
    tasks.set(++timer, callback);
    return timer;
  };
  const cancel = (id: number) => tasks.delete(id);
  const globals: Record<string, unknown> = {
    ...runInNewContext(
      "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
    ),
    __tansy: {
      ...host,
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
    },
    console: {
      log() {},
      info() {},
      warn() {},
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    // A deterministic clock: each read is 1 s later, so the stall loop ends.
    performance: { now: () => (clock += 1_000) },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  runInContext(script, createContext(globals));
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  drain();
  return {
    batches,
    errors,
    event(event: Event) {
      receivers?.event(event);
      drain();
    },
    clockReads: () => clock / 1_000,
  };
}

type Runtime = ReturnType<typeof realm>;

interface Node {
  props: Props;
  raw?: string;
  children: number[];
}

/** Replays native operations, including reorders, so assertions see final row order. */
function tree(runtime: Runtime) {
  const nodes = new Map<number, Node>();
  const get = (id: number): Node => {
    const node = nodes.get(id);
    if (!node) throw new Error(`Missing node ${id}`);
    return node;
  };
  nodes.set(0, { props: {}, children: [] });
  for (const batch of runtime.batches) {
    for (const op of batch.ops) {
      if (op.op === "create") {
        nodes.set(op.id, {
          props: op.kind.view ?? op.kind.text ?? {},
          ...(op.kind.raw === undefined ? {} : { raw: op.kind.raw }),
          children: [],
        });
      } else if (op.op === "text") get(op.id).raw = op.text;
      else if (op.op === "patch") {
        const node = get(op.id);
        for (const [key, patch] of Object.entries(op.props)) {
          if (patch && typeof patch === "object" && "set" in patch)
            Object.assign(node.props, { [key]: patch.set });
          else if (patch === "reset") Reflect.deleteProperty(node.props, key);
        }
      } else if (op.op === "append" || op.op === "insert") {
        for (const node of nodes.values())
          node.children = node.children.filter((child) => child !== op.child);
        const parent = get(op.parent);
        const index =
          op.op === "insert" ? parent.children.indexOf(op.before) : -1;
        parent.children.splice(
          index < 0 ? parent.children.length : index,
          0,
          op.child,
        );
      } else if (op.op === "remove") {
        const parent = get(op.parent);
        parent.children = parent.children.filter((child) => child !== op.child);
      } else if (op.op === "destroy") nodes.delete(op.id);
    }
  }
  const text = (id: number): string => {
    const node = get(id);
    return node.raw ?? node.children.map(text).join("");
  };
  const labelled = (label: string): number => {
    const table = [...nodes].find(([, node]) => node.props.table);
    const descendants = new Set<number>();
    const visit = (id: number) => {
      descendants.add(id);
      for (const child of get(id).children) visit(child);
    };
    if (table) visit(table[0]);
    const headerTitle = ["Name", "Size", "Kind", "Date Modified"].includes(
      label,
    );
    const matches = [...nodes].filter(
      ([id, node]) =>
        node.props.accessibility?.label === label &&
        (!headerTitle || descendants.has(id)),
    );
    expect(matches).toHaveLength(1);
    const match = matches[0];
    if (!match) throw new Error(`Missing ${label}`);
    return match[0];
  };
  const body = labelled("100,000 files");
  const header = [...nodes].find(
    ([, node]) =>
      node.props.split &&
      node.children.some((child) => get(child).props.split_pane),
  );
  // Card 36 also has splits: select the header containing the Name button.
  const name = labelled("Name");
  const pane = [...nodes].find(([, node]) => node.children.includes(name));
  const fileHeader = [...nodes].find(([, node]) =>
    node.children.includes(pane?.[0] ?? -1),
  );
  if (!header || !fileHeader) throw new Error("Missing table header");
  return { nodes, get, text, labelled, body, header: fileHeader[0] };
}

function press(runtime: Runtime, label: string) {
  runtime.event({
    node: tree(runtime).labelled(label),
    kind: "press",
    priority: "discrete",
  });
}

function fileNames(runtime: Runtime) {
  const current = tree(runtime);
  return current.get(current.body).children.map((row) => {
    const cell = current.get(row).children[0];
    if (cell === undefined) throw new Error("Missing name cell");
    return current.text(cell);
  });
}

function expectedNames(indices: number[]) {
  return indices.map(
    (index) =>
      `File ${String(index).padStart(6, "0")}.${["txt", "png", "pdf", "csv"][index % 4]}`,
  );
}

function allText(runtime: Runtime) {
  const current = tree(runtime);
  return [...current.nodes.values()].flatMap((node) =>
    node.raw === undefined ? [] : [node.raw],
  );
}

test("card 40 ends the right column with a four-column, inset, windowed file table", () => {
  const runtime = realm();
  const current = tree(runtime);
  const tables = [...current.nodes].filter(([, node]) => node.props.table);
  expect(tables).toHaveLength(1);
  // The card sets only the height; the AppKit inset, on the header and the
  // body so the scroller reaches the table's edge, and the Light
  // controlBackgroundColor are the Table's own.
  expect(tables[0]?.[1].props).toMatchObject({
    table: { alternating: true },
    style: {
      height: { points: 320 },
      padding: [0, 0, 0, 0],
      background: [255, 255, 255, 255],
    },
  });
  expect(current.get(current.body).props.style?.padding).toEqual([
    5, 10, 0, 10,
  ]);
  // 27 points of header above the 1-point rule: AppKit's 28 in total.
  expect(current.get(current.header).props.style).toMatchObject({
    height: { points: 27 },
    padding: [0, 10, 0, 10],
  });
  expect(current.get(current.body).props.list).toMatchObject({
    selection: { mode: "multiple" },
    windowed: true,
  });
  expect(current.get(current.header).children).toHaveLength(4);
  for (const label of ["Name", "Size", "Kind", "Date Modified"])
    expect(current.get(current.labelled(label)).props.press).toBe(true);
  expect(
    runtime.batches
      .flatMap((batch) => batch.ops)
      .find((op) => op.op === "list_rows" && op.id === current.body),
  ).toMatchObject({ count: 100_000 });
  const rows = current.get(current.body).children;
  expect(rows).toHaveLength(10);
  for (const row of rows) {
    expect(
      current
        .get(row)
        .children.map((cell) => current.get(cell).props.table_cell?.column),
    ).toEqual([0, 1, 2, 3]);
  }
  expect(fileNames(runtime)).toEqual(
    expectedNames([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
  );
  expect(allText(runtime)).toEqual(
    expect.arrayContaining([
      "40 · Table",
      "0 selected",
      "Sorted by Name, ascending",
      "1.0 KB",
    ]),
  );
  const card = [...current.nodes].find(([, node]) =>
    node.children.some((child) => current.text(child) === "40 · Table"),
  );
  const column = [...current.nodes].find(([, node]) =>
    node.children.includes(card?.[0] ?? -1),
  );
  expect(column?.[1].children.at(-1)).toBe(card?.[0]);
  const grid = [...current.nodes].find(([, node]) =>
    node.children.includes(column?.[0] ?? -1),
  );
  expect(grid?.[1].children[2]).toBe(column?.[0]);
  expect(runtime.errors).toEqual([]);
});

test("100k-file header sorts commit rows and the moving indicator together", () => {
  const runtime = realm();
  for (const { label, indices, direction } of [
    {
      label: "Name",
      indices: [
        99999, 99998, 99997, 99996, 99995, 99994, 99993, 99992, 99991, 99990,
      ],
      direction: "descending",
    },
    {
      label: "Date Modified",
      indices: [
        1677, 5327, 8977, 12627, 16277, 19927, 23577, 27227, 30877, 34527,
      ],
      direction: "descending",
    },
    {
      label: "Size",
      indices: [
        0, 17679, 35358, 53037, 70716, 88395, 6314, 23993, 41672, 59351,
      ],
      direction: "ascending",
    },
    {
      label: "Kind",
      indices: [0, 4, 8, 12, 16, 20, 24, 28, 32, 36],
      direction: "ascending",
    },
  ]) {
    const node = tree(runtime).labelled(label);
    const before = runtime.batches.length;
    // Observational only: timing never determines test success.
    const start = performance.now();
    runtime.event({ node, kind: "press", priority: "discrete" });
    console.info(
      `Table 100k ${label} header → commit: ${(performance.now() - start).toFixed(2)} ms`,
    );
    expect(runtime.batches).toHaveLength(before + 1);
    expect(fileNames(runtime)).toEqual(expectedNames(indices));
    const current = tree(runtime);
    for (const title of ["Name", "Size", "Kind", "Date Modified"]) {
      const props = current.get(current.labelled(title)).props;
      expect(props.accessibility?.hint).toBe(
        title === label ? `Sorted ${direction}` : undefined,
      );
      expect(current.text(current.labelled(title))).toBe(
        title === label
          ? `${title}${direction === "ascending" ? "▲" : "▼"}`
          : title,
      );
    }
    expect(allText(runtime)).toContain(
      `Sorted by ${label === "Date Modified" ? "Date" : label}, ${direction}`,
    );
  }
  expect(runtime.errors).toEqual([]);
});

test("resize snapshots update live widths, save only on release, and reset requests all but the last column", () => {
  const runtime = realm();
  const current = tree(runtime);
  const panes = current.get(current.header).children;
  const initial = "Name: 130 / Size: 65 / Kind: 85 / Date Modified: 110";
  for (const active of [true, false]) {
    const before = runtime.batches.length;
    const sizes = active ? [140, 55, 85, 110] : [150, 45, 85, 110];
    runtime.event({
      node: current.header,
      kind: "split_change",
      priority: "continuous",
      active,
      panes: panes.map((node, index) => ({
        node,
        size: sizes[index] ?? 0,
        collapsed: false,
      })),
    });
    expect(runtime.batches).toHaveLength(before + 1);
    const changed = `Name: ${sizes[0]} / Size: ${sizes[1]} / Kind: 85 / Date Modified: 110`;
    expect(allText(runtime)).toContain(`Widths · ${changed}`);
    expect(allText(runtime)).toContain(`Saved · ${active ? initial : changed}`);
    expect(runtime.batches.at(-1)?.ops.every((op) => op.op === "text")).toBe(
      true,
    );
  }
  const before = runtime.batches.length;
  press(runtime, "Reset widths");
  expect(runtime.batches).toHaveLength(before + 1);
  // Only Name, Size and Kind are pinned. Requesting Date too pinned all four
  // at one holding tier, and native scaled them together to fit (TB-8 saw
  // 177.5/89/116/150.5 in a 556.5-point table: 533.5/390 of each request).
  expect(runtime.batches.at(-1)?.ops).toEqual(
    panes.slice(0, 3).map((id, index) => ({
      op: "set_split_pane",
      id,
      size: [130, 65, 85][index],
    })),
  );
  // Native's answer for that table: the requested columns exactly, the last
  // column taking the remaining 533.5 - 280 points. The readouts follow it.
  runtime.event({
    node: current.header,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: panes.map((node, index) => ({
      node,
      size: [130, 65, 85, 253.5][index] ?? 0,
      collapsed: false,
    })),
  });
  const reset = "Name: 130 / Size: 65 / Kind: 85 / Date Modified: 254";
  expect(allText(runtime)).toContain(`Widths · ${reset}`);
  expect(allText(runtime)).toContain(`Saved · ${reset}`);
  // A second Reset requests the same three widths again, never the last column.
  press(runtime, "Reset widths");
  expect(
    runtime.batches
      .at(-1)
      ?.ops.filter((op) => op.op === "set_split_pane")
      .map((op) => op.id),
  ).toEqual(panes.slice(0, 3));
  expect(runtime.errors).toEqual([]);
});

test("native multiple selection updates the count without changing file order", () => {
  const runtime = realm();
  const current = tree(runtime);
  const before = runtime.batches.length;
  runtime.event({
    node: current.body,
    kind: "selection_change",
    priority: "discrete",
    revision: 1,
    rows_revision: 1,
    ranges: [{ start: 0, count: 2 }],
    anchor: 0,
    cursor: 1,
    sync: false,
  });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(allText(runtime)).toContain("2 selected");
  expect(fileNames(runtime)).toEqual(
    expectedNames([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
  );
  expect(runtime.errors).toEqual([]);
});
