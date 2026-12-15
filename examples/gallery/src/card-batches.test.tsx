import { expect, test } from "vitest";
import {
  createdProps,
  findCreated,
  hasRole,
  type NodeProps,
} from "../../../packages/dekto/src/created-props.test-helper.js";
import type { ServiceHost } from "../../../packages/dekto/src/host.js";
import type {
  Batch,
  EnvironmentSnapshot,
  Event,
  MenuItem,
} from "../../../packages/dekto/src/protocol.js";
import { startupEnvironment } from "../../../packages/dekto/src/realm.test-helper.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

// Cards whose tests read the gallery's whole batches. The bundle is a development
// build, so `warnings` holds React's development warnings and a test that expects it
// empty means something.
const script = await compileGallery({ development: true });

// Counts actual row calls, including calls whose equal output would emit no ops.
const rowCountingScript = `globalThis.galleryRowCalls = 0;${script.replace(
  /function listRow\(index, label\) \{/,
  "$& globalThis.galleryRowCalls++;",
)}`;

type Props = NodeProps;

/** The gallery in a fresh realm; `countRows` runs the row-counting bundle. */
function galleryRuntime(
  now?: () => number,
  services: Partial<ServiceHost> = {},
  countRows = false,
) {
  const realm = createGalleryRealm(countRows ? rowCountingScript : script, {
    ...(now === undefined ? {} : { now }),
    services: () => services,
  });
  return {
    batches: realm.batches,
    drain: realm.drain,
    rowCalls: () => realm.globals.galleryRowCalls,
    environment(snapshot: EnvironmentSnapshot) {
      realm.deliverEnvironment(snapshot);
    },
    errors: realm.errors,
    warnings: realm.warnings,
    event(event: Event) {
      realm.event(event);
    },
    press(node: number) {
      realm.event({ node, kind: "press", priority: "discrete" });
    },
  };
}

test("gallery Button card mounts and activates only enabled buttons", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  const batch = runtime.batches[0];
  const labelled = (label: string) =>
    findCreated(
      batch,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
  const enabled = labelled("Press button");
  labelled("Custom accent");
  const disabled = labelled("Disabled button");
  expect(JSON.stringify(batch)).toContain("22 · Button");
  runtime.press(disabled);
  expect(runtime.batches).toHaveLength(1);
  runtime.press(enabled);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Button presses: 1");
  expect(runtime.errors).toEqual([]);
});

test("gallery Large list card mounts every row once and changes only row 0 or the wrapper", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  const mounted = runtime.batches[0];
  const ops = mounted?.ops ?? [];
  expect(JSON.stringify(mounted)).toContain("9 · Large list: 1000 rows");
  const raws = (match: (text: string) => boolean) =>
    ops.flatMap((operation) =>
      operation.op === "create" &&
      "raw" in operation.kind &&
      match(operation.kind.raw)
        ? [{ id: operation.id, text: operation.kind.raw }]
        : [],
    );
  const onlyRaw = (text: string) => {
    const [first, ...rest] = raws((candidate) => candidate === text);
    if (!first || rest.length) throw new Error(`expected one raw ${text}`);
    return first.id;
  };
  const children = (parent: number) =>
    ops.flatMap((operation) =>
      operation.op === "append" && operation.parent === parent
        ? [operation.child]
        : [],
    );
  const parentOf = (child: number) => {
    const [parent, ...rest] = ops.flatMap((operation) =>
      operation.op === "append" && operation.child === child
        ? [operation.parent]
        : [],
    );
    if (parent === undefined || rest.length)
      throw new Error(`expected one parent of ${child}`);
    return parent;
  };
  // Each row's number column is distinct, so it names exactly one row.
  const numbers = raws((text) => /^#\d+$/.test(text)).map(({ text }) => text);
  expect(numbers).toHaveLength(1000);
  expect(new Set(numbers).size).toBe(1000);
  const firstRow = parentOf(parentOf(onlyRaw("#0")));
  const lastRow = parentOf(parentOf(onlyRaw(`#${(999 * 7919) % 10007}`)));
  const scrollView = parentOf(firstRow);
  expect(parentOf(lastRow)).toBe(scrollView);
  const rows = children(scrollView);
  expect(rows).toHaveLength(1000);
  expect(rows[0]).toBe(firstRow);
  expect(rows.at(-1)).toBe(lastRow);
  const [label] = children(firstRow);
  const [labelRaw] = children(label ?? -1);
  expect(labelRaw).toBeDefined();

  runtime.press(parentOf(parentOf(onlyRaw("Edit row 0"))));
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "append_text",
      id: labelRaw,
      text: ", edited 1 time, now long enough to wrap onto another line and push every row below it down",
    },
  ]);

  // Hiding patches one ancestor of the rows: every row stays mounted, so the
  // scroll position survives.
  const ancestors = (node: number): number[] => {
    const parent = ops.find(
      (operation) => operation.op === "append" && operation.child === node,
    );
    return parent?.op === "append"
      ? [parent.parent, ...ancestors(parent.parent)]
      : [];
  };
  runtime.press(parentOf(parentOf(onlyRaw("Hide list"))));
  const [buttonLabel, patch, ...others] = runtime.batches[2]?.ops ?? [];
  expect(others).toEqual([]);
  expect(buttonLabel).toMatchObject({ op: "text", text: "Show list" });
  expect(patch).toMatchObject({
    op: "patch",
    props: { hidden: { set: true } },
  });
  expect(ancestors(scrollView)).toContain(
    patch?.op === "patch" ? patch.id : undefined,
  );
  expect(runtime.errors).toEqual([]);
});

/** Each raw text node's content and parent across `batches`, in emission order. */
function texts(batches: Batch[]) {
  const raws = new Map<number, string>();
  const parents = new Map<number, number>();
  for (const batch of batches)
    for (const op of batch.ops) {
      if (op.op === "create" && "raw" in op.kind) raws.set(op.id, op.kind.raw);
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
    }
  /** The parent of the raw node holding exactly `content`. */
  const owner = (content: string) => {
    const ids = [...raws].filter(([, raw]) => raw === content);
    if (ids.length !== 1)
      throw new Error(`expected one ${content}, got ${ids}`);
    const parent = parents.get(ids[0]?.[0] ?? -1);
    if (parent === undefined) throw new Error(`${content} is detached`);
    return parent;
  };
  return { owner, parents };
}

test("gallery Selectable text card mounts its selectable paragraphs and press targets", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("25 · Selectable text");
  const nodes = createdProps(mounted);
  const { owner, parents } = texts(runtime.batches);
  const error = owner(
    "Error E1042: the bundle signature does not match the public key.",
  );
  const address = owner("Ship to ");
  const bold = owner("Ada Lovelace");
  const link = owner("Open in Maps");
  const selectable = [...nodes]
    .filter(([, props]) => props.selectable === true)
    .map(([id]) => id);
  // Error, address and the scrolled article; the dialog's paragraph mounts on open.
  expect(selectable).toHaveLength(3);
  expect(selectable).toEqual(expect.arrayContaining([error, address]));
  const article = selectable.find((id) => id !== error && id !== address);
  expect(
    nodes.get(parents.get(parents.get(article ?? -1) ?? -1) ?? -1),
  ).toMatchObject({
    scroll: expect.anything(),
  });
  // Spans sit inside the address and are not selectable themselves.
  expect(parents.get(bold)).toBe(address);
  expect(parents.get(link)).toBe(address);
  expect(nodes.get(bold)).not.toHaveProperty("selectable");
  expect(nodes.get(link)).toMatchObject({ press: true });
  expect(nodes.get(link)).not.toHaveProperty("selectable");
  // The Pressable row's label is plain text inside a press target.
  const label = owner("This row is a Pressable, so its text never selects");
  expect(nodes.get(label)).not.toHaveProperty("selectable");
  const row = parents.get(label) ?? -1;
  expect(nodes.get(row)).toMatchObject({ press: true });
  runtime.press(link);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Map link presses: 1 · row presses: 0",
  );
  runtime.press(row);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Map link presses: 1 · row presses: 1",
  );
  const open = findCreated(
    mounted,
    (props) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Open dialog",
  );
  runtime.press(open);
  const opened = runtime.batches.at(-1);
  const dialog = texts(runtime.batches).owner("Order 7F3K-22Q9 is confirmed.");
  expect(createdProps(opened).get(dialog)).toMatchObject({ selectable: true });
  expect(runtime.errors).toEqual([]);
});

test("gallery List scrolling card emits one targeted scroll per action and appends chat in that batch", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("23 · List scrolling");
  const nodes = createdProps(mounted);
  const largeList = findCreated(mounted, (props) => {
    const list = props.list as
      | { windowed?: boolean; item_extent?: number }
      | undefined;
    return list?.windowed === true && list.item_extent === 30;
  });
  const chatList = findCreated(mounted, (props) => {
    const list = props.list as { estimated_item_extent?: number } | undefined;
    return list?.estimated_item_extent === 40;
  });
  const sectionList = findCreated(mounted, (props) => {
    const list = props.list as
      | { item_extent?: number; row_metadata?: unknown[] }
      | undefined;
    return list?.item_extent === 30 && list.row_metadata?.length === 3;
  });
  expect(nodes.get(sectionList)).toMatchObject({
    list: {
      row_metadata: [
        { index: 0, kind: "header", sticky: true },
        { index: 13, kind: "header", sticky: true },
        { index: 26, kind: "header", sticky: true },
      ],
    },
  });
  expect(
    mounted?.ops.find(
      (operation) => operation.op === "list_rows" && operation.id === largeList,
    ),
  ).toMatchObject({
    count: 100_000,
    mounted: [{ start: 0, count: 10 }],
  });
  let messageNumber = 12;
  for (const { label, id, target, status } of [
    {
      label: "Top",
      id: largeList,
      target: { index: 0, view_position: 0, view_offset: 0 },
      status: "Top",
    },
    {
      label: "Row 50,000 centred",
      id: largeList,
      target: { index: 50_000, view_position: 0.5, view_offset: 0 },
      status: "Row 50,000 centred",
    },
    { label: "End", id: largeList, target: { end: true }, status: "End" },
    {
      label: "Offset 1,000 pt",
      id: largeList,
      target: { offset: 1_000 },
      status: "Offset 1,000 pt",
    },
    {
      label: "Section One",
      id: sectionList,
      target: { index: 1, view_position: 0, view_offset: 0 },
      status: "Section One",
    },
    {
      label: "Section Two",
      id: sectionList,
      target: { index: 14, view_position: 0, view_offset: 0 },
      status: "Section Two",
    },
    {
      label: "Section Three",
      id: sectionList,
      target: { index: 27, view_position: 0, view_offset: 0 },
      status: "Section Three",
    },
    {
      label: "Send",
      id: chatList,
      target: { end: true },
      status: "Send · appended and followed",
    },
    {
      label: "Send",
      id: chatList,
      target: { end: true },
      status: "Send · appended and followed",
    },
  ]) {
    const button = findCreated(
      mounted,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
    const before = runtime.batches.length;
    runtime.press(button);
    expect(runtime.batches).toHaveLength(before + 1);
    const batch = runtime.batches.at(-1);
    expect(
      batch?.ops.filter((operation) => operation.op === "scroll_list"),
    ).toEqual([{ op: "scroll_list", id, ...target }]);
    if (label === "Send") {
      messageNumber++;
      const raw = batch?.ops.find(
        (operation) =>
          operation.op === "create" &&
          typeof operation.kind === "object" &&
          "raw" in operation.kind &&
          operation.kind.raw === `Message ${messageNumber}`,
      );
      expect(raw).toBeDefined();
      expect(batch?.ops).toContainEqual(
        expect.objectContaining({ op: "append", parent: chatList }),
      );
    } else {
      expect(JSON.stringify(batch)).toContain(`Last action: ${status}`);
    }
  }
  expect(runtime.errors).toEqual([]);
});

test("gallery List scrolling JS block reports completion without requesting a scroll", () => {
  // Advance a logical clock instead of spending real time in the busy-wait.
  let milliseconds = 0;
  const runtime = galleryRuntime(() => milliseconds++);
  const button = findCreated(
    runtime.batches[0],
    (props) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Block JS 2 s",
  );
  const before = milliseconds;
  runtime.press(button);
  expect(milliseconds - before).toBeGreaterThanOrEqual(2_000);
  expect(runtime.batches).toHaveLength(2);
  expect(
    runtime.batches[1]?.ops.filter(
      (operation) => operation.op === "scroll_list",
    ),
  ).toEqual([]);
  expect(JSON.stringify(runtime.batches[1])).toContain(
    "Last action: Blocked JS for 2 s",
  );
  expect(runtime.errors).toEqual([]);
});

test("gallery Menu bar card declares the menu and title once and patches only what changes", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("24 · Menu bar & title");
  const ofKind = (batch: Batch | undefined, kind: string) =>
    (batch?.ops ?? []).filter((operation) => operation.op === kind);
  const [menuOp, ...extraMenus] = ofKind(mounted, "menu_bar");
  expect(extraMenus).toEqual([]);
  expect(ofKind(mounted, "window")).toEqual([
    { op: "window", root: 0, title: "Dekto gallery", edited: false },
  ]);
  if (menuOp?.op !== "menu_bar" || !menuOp.menu)
    throw new Error("expected a menu declaration");
  // Item tokens are allocated per declaration, so compare without them.
  const tokens: number[] = [];
  const withoutTokens = (value: unknown): unknown =>
    JSON.parse(JSON.stringify(value), (key, entry) => {
      if (key !== "item") return entry;
      tokens.push(entry);
      return "token";
    });
  const command = (label: string, extra: Props = {}) => ({
    item: "token",
    label,
    checked: false,
    disabled: false,
    ...extra,
  });
  const declaration = (toolbar: boolean) => ({
    app_items: [],
    menus: [
      {
        label: "File",
        items: [
          command("New", { shortcut: { key: "n", mods: ["cmd", "shift"] } }),
          command("Open…"),
          { separator: true },
          command("Revert", { disabled: true }),
          {
            label: "Export",
            items: [command("As PDF"), command("As PNG")],
          },
        ],
      },
      { standard: "edit" },
      {
        label: "View",
        items: [command("Show toolbar", { checked: toolbar })],
      },
      { standard: "window" },
    ],
  });
  expect(withoutTokens(menuOp.menu)).toEqual(declaration(true));
  expect(new Set(tokens).size).toBe(6);

  const latestMenu = () => {
    const operation = runtime.batches
      .flatMap((batch) => ofKind(batch, "menu_bar"))
      .at(-1);
    if (operation?.op !== "menu_bar" || !operation.menu)
      throw new Error("expected a menu declaration");
    return operation.menu;
  };
  const token = (path: readonly string[]) => {
    let items: MenuItem[] = latestMenu().menus.flatMap((menu) =>
      "items" in menu && menu.label === path[0] ? menu.items : [],
    );
    for (const label of path.slice(1, -1))
      items = items.flatMap((entry) =>
        "items" in entry && entry.label === label ? entry.items : [],
      );
    const found = items.find(
      (entry) => "item" in entry && entry.label === path.at(-1),
    );
    if (!found || !("item" in found)) throw new Error(`no item ${path}`);
    return found.item;
  };
  const select = (path: readonly string[]) =>
    runtime.event({
      node: 0,
      kind: "menu_select",
      item: token(path),
      priority: "discrete",
    });
  const labelled = (label: string) =>
    findCreated(
      mounted,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );

  // The Switch and the View menu checkmark share one state: a toggle sends one
  // batch whose menu changes only that item's checkmark.
  // The Switch is named natively by its text, so find it as that text's
  // nearest switch ancestor.
  const switchNamed = (text: string) => {
    const ops = mounted?.ops ?? [];
    const raw = ops.find(
      (operation) =>
        operation.op === "create" &&
        "raw" in operation.kind &&
        operation.kind.raw === text,
    );
    const switches = createdProps(mounted);
    let node = raw?.op === "create" ? raw.id : undefined;
    while (node !== undefined) {
      const props = switches.get(node);
      if (props && hasRole("switch")(props)) return node;
      const child = node;
      const parent = ops.find(
        (operation) => operation.op === "append" && operation.child === child,
      );
      node = parent?.op === "append" ? parent.parent : undefined;
    }
    throw new Error(`no switch named ${text}`);
  };
  runtime.press(switchNamed("Show toolbar"));
  expect(runtime.batches).toHaveLength(2);
  const toggled = runtime.batches[1];
  expect(ofKind(toggled, "menu_bar")).toHaveLength(1);
  expect(ofKind(toggled, "window")).toEqual([]);
  expect(withoutTokens(latestMenu())).toEqual(declaration(false));
  expect(toggled?.ops).toContainEqual(
    expect.objectContaining({ op: "patch", props: { hidden: { set: true } } }),
  );

  select(["File", "New"]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    expect.objectContaining({
      op: "text",
      text: "Last menu command: File › New",
    }),
  ]);

  // The checkmark item toggles back from the menu and reports itself.
  select(["View", "Show toolbar"]);
  expect(runtime.batches).toHaveLength(4);
  expect(withoutTokens(latestMenu())).toEqual(declaration(true));
  expect(JSON.stringify(runtime.batches[3])).toContain(
    "Last menu command: View › Show toolbar",
  );

  select(["File", "Export", "As PNG"]);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Last menu command: File › Export › As PNG",
  );

  const change = labelled("Make a change");
  runtime.press(change);
  const changed = runtime.batches.length;
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: "Dekto gallery — Edited", edited: true },
  ]);
  // A second change re-renders the card with fresh, equal declarations.
  runtime.press(change);
  expect(runtime.batches).toHaveLength(changed);

  runtime.press(labelled("Save"));
  expect(runtime.batches).toHaveLength(changed + 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: "Dekto gallery", edited: false },
  ]);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery Tooltips card declares every tooltip once and re-renders without a batch", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("26 · Tooltips");
  const tooltipOf = (props: Props) =>
    (props.accessibility as { tooltip?: string } | undefined)?.tooltip;
  const withTooltip = (batch: Batch | undefined, tooltip: string) =>
    findCreated(batch, (props) => tooltipOf(props) === tooltip);
  const labelled = (batch: Batch | undefined, label: string) =>
    findCreated(
      batch,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
  const nodes = createdProps(mounted);

  const toolbar = [
    ["Bold", "Bold (⌘B)"],
    ["Italic", "Italic (⌘I)"],
    ["Underline", "Underline (⌘U)"],
    ["Strikethrough", "Strikethrough (⇧⌘X)"],
    ["Paragraph marks", "Show paragraph marks"],
  ] as const;
  for (const [label, tooltip] of toolbar)
    expect(tooltipOf(nodes.get(labelled(mounted, label)) ?? {})).toBe(tooltip);

  const long = tooltipOf(nodes.get(labelled(mounted, "Long tooltip")) ?? {});
  expect(long?.split("\n")).toHaveLength(4);
  expect(long).toContain("Explicit line breaks start a new line.\n\n");
  expect(new TextEncoder().encode(long).length).toBeLessThanOrEqual(4096);

  // The Text keeps its implicit role; only the tooltip is declared.
  expect(
    nodes.get(withTooltip(mounted, "Plain text can carry a tooltip too.")),
  ).toMatchObject({
    accessibility: { tooltip: "Plain text can carry a tooltip too." },
  });
  // Every one of the 20 rows mounts with its own tooltip.
  for (const row of [1, 7, 20]) withTooltip(mounted, `Row ${row} of 20`);
  expect(
    [...nodes.values()].filter((props) =>
      /^Row \d+ of 20$/.test(tooltipOf(props) ?? ""),
    ),
  ).toHaveLength(20);
  withTooltip(
    mounted,
    "This tooltip stays inside the window near its right edge.",
  );
  // The dialog is closed at mount.
  expect(JSON.stringify(mounted)).not.toContain("Closes this dialog");

  // Pressing a tool changes only the status text; pressing it again re-renders
  // the card with equal declarations and sends nothing.
  const bold = labelled(mounted, "Bold");
  runtime.press(bold);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    expect.objectContaining({ op: "text", text: "Last tool: Bold" }),
  ]);
  runtime.press(bold);
  expect(runtime.batches).toHaveLength(2);

  runtime.press(labelled(mounted, "Open tooltip dialog"));
  expect(runtime.batches).toHaveLength(3);
  const opened = runtime.batches[2];
  expect(JSON.stringify(opened)).toContain("Tooltip dialog");
  withTooltip(opened, "Keeps the dialog open");
  const close = withTooltip(opened, "Closes this dialog");
  runtime.press(close);
  expect(runtime.batches).toHaveLength(4);
  expect(
    runtime.batches[3]?.ops.some((operation) => operation.op === "remove"),
  ).toBe(true);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery Host APIs toolbar responds locally and unchanged samples send no batch", () => {
  const runtime = galleryRuntime(undefined, {}, true);
  expect(runtime.errors).toEqual([]);
  expect(JSON.stringify(runtime.batches[0])).toContain("27 · Host APIs");
  expect(JSON.stringify(runtime.batches[0])).toContain("Host toolbar: compact");
  const rows = runtime.rowCalls();
  expect(rows).toBe(1000);
  const snapshot = (revision: number, width: number): EnvironmentSnapshot =>
    startupEnvironment({
      revision,
      window: { width, height: 600, scale: 1, font_scale: 1 },
    });
  runtime.environment(snapshot(1, 850));
  expect(runtime.batches).toHaveLength(1);
  runtime.environment(snapshot(2, 900));
  const changed = runtime.batches.at(-1);
  expect(changed?.ops).toHaveLength(2);
  expect(changed?.ops).toContainEqual({
    op: "text",
    id: expect.any(Number),
    text: "Host toolbar: regular",
  });
  expect(changed?.ops).toContainEqual({
    op: "patch",
    id: expect.any(Number),
    props: { style: { set: { direction: "row", gap: 6 } } },
  });
  runtime.environment(snapshot(3, 900));
  expect(runtime.batches).toHaveLength(2);
  runtime.environment({ ...snapshot(4, 900), color_scheme: "dark" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Color scheme: dark",
  );
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("[33,37,41,255]");
  runtime.environment(snapshot(5, 899));
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Host toolbar: compact",
  );
  expect(runtime.rowCalls()).toBe(rows);
  expect(runtime.errors).toEqual([]);
});

test("gallery Host APIs services submit facade requests and display fake completions", async () => {
  type Request = { root: number; op: string; text?: string; url?: string };
  const requests: Request[] = [];
  let finish: ((result: string | boolean | undefined) => void) | undefined;
  let fail: ((error: Error) => void) | undefined;
  const service = (request: Request) => {
    requests.push(request);
    return new Promise<string | boolean | undefined>((resolve, reject) => {
      finish = resolve;
      fail = reject;
    });
  };
  const runtime = galleryRuntime(undefined, {
    // The request's discriminant fixes each result; tests complete the matching kind.
    clipboard: service as ServiceHost["clipboard"],
    linking: service as ServiceHost["linking"],
  });
  const press = (label: string) => {
    runtime.press(
      findCreated(
        runtime.batches[0],
        (props) =>
          (props.accessibility as { label?: string } | undefined)?.label ===
          label,
      ),
    );
  };
  const complete = async (
    result: string | boolean | undefined,
    code?: string,
  ) => {
    if (!finish || !fail) throw new Error("No pending fake service");
    if (code) fail(Object.assign(new Error("Fake host rejection"), { code }));
    else finish(result);
    // Drain adoption by the async facade, then its status reaction. No clocks involved.
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    runtime.drain();
  };
  const status = (text: string) =>
    expect(JSON.stringify(runtime.batches.at(-1))).toContain(text);
  press("Copy sample text");
  status("Copy: pending");
  expect(requests.at(-1)).toEqual({
    root: 0,
    op: "set_string",
    text: "Hello from Dekto Host APIs",
  });
  await complete(undefined);
  status("Copy: submitted (best effort)");
  press("Copy sample text");
  await complete(undefined, "rate_limited");
  status("Copy: rate_limited");
  press("Read clipboard");
  expect(requests.at(-1)).toEqual({ root: 0, op: "get_string" });
  await complete(undefined, "permission_denied");
  status("Read: permission_denied");
  press("Read clipboard");
  await complete(undefined, "unavailable");
  status("Read: unavailable");
  press("Can open https://example.com?");
  expect(requests.at(-1)).toEqual({
    root: 0,
    op: "can_open_url",
    url: "https://example.com",
  });
  await complete(true);
  status("Can open: true");
  press("Can open https://example.com?");
  await complete(false);
  status("Can open: false");
  press("Can open https://example.com?");
  await complete(undefined, "unavailable");
  status("Can open: unavailable");
  press("Open https://example.com");
  expect(requests.at(-1)).toEqual({
    root: 0,
    op: "open_url",
    url: "https://example.com",
  });
  await complete(undefined);
  status("Open: accepted by OS");
  press("Open https://example.com");
  await complete(undefined, "open_failed");
  status("Open: open_failed");
  expect(runtime.errors).toEqual([]);
});

test("gallery Segments & radios card declares each focus group and patches only the changed items", () => {
  const runtime = galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("28 · Segments & radios");
  const nodes = createdProps(mounted);
  const parents = new Map<number, number>();
  const children = new Map<number, number[]>();
  for (const operation of mounted?.ops ?? [])
    if (operation.op === "append") {
      parents.set(operation.child, operation.parent);
      children.set(operation.parent, [
        ...(children.get(operation.parent) ?? []),
        operation.child,
      ]);
    }
  type Declared = {
    role?: string;
    label?: string;
    state?: { checked?: boolean; disabled?: boolean };
  };
  const accessibility = (id: number) =>
    (nodes.get(id)?.accessibility ?? {}) as Declared;
  const group = (label: string) =>
    findCreated(
      mounted,
      (props) =>
        (props.accessibility as Declared | undefined)?.label === label &&
        props.focus_group !== undefined,
    );
  const expectGroup = (
    label: string,
    role: string,
    focusGroup: Props,
    items: readonly [label: string, checked: boolean, enabled: boolean][],
  ) => {
    const id = group(label);
    expect(nodes.get(id)?.focus_group).toEqual(focusGroup);
    expect(accessibility(id).role).toBe(role);
    const members = children.get(id) ?? [];
    expect(members.map((member) => accessibility(member).label)).toEqual(
      items.map(([itemLabel]) => itemLabel),
    );
    for (const [index, [, checked, enabled]] of items.entries()) {
      const member = members[index] ?? -1;
      if (role === "toolbar") {
        expect(accessibility(member).role).toBe("button");
        expect(nodes.get(member)?.press).toBe(true);
        continue;
      }
      expect(accessibility(member).role).toBe("radio");
      expect(accessibility(member).state?.checked ?? false).toBe(checked);
      expect(accessibility(member).state?.disabled ?? false).toBe(!enabled);
      expect(nodes.get(member)?.focusable ?? false).toBe(enabled && "keyboard");
      expect(nodes.get(member)?.press ?? false).toBe(enabled);
    }
    return members;
  };
  const density = expectGroup(
    "Density",
    "radiogroup",
    { orientation: "horizontal", wrap: true, activation: "manual" },
    [
      ["Tight", true, true],
      ["Regular", false, true],
      ["Roomy", false, true],
      ["Spacious", false, false],
    ],
  );
  const layout = expectGroup(
    "Layout",
    "radiogroup",
    { orientation: "horizontal", wrap: true, activation: "automatic" },
    [
      ["List", true, true],
      ["Grid", false, true],
      ["Columns", false, true],
    ],
  );
  const shipping = expectGroup(
    "Shipping",
    "radiogroup",
    { orientation: "vertical", wrap: true, activation: "automatic" },
    [
      ["Standard", true, true],
      ["Express", false, true],
      ["Overnight", false, true],
    ],
  );
  const alignment = expectGroup(
    "Alignment",
    "radiogroup",
    { orientation: "horizontal", wrap: true, activation: "automatic" },
    [
      ["Left", true, true],
      ["Center", false, true],
      ["Right", false, true],
      ["Justify", false, false],
    ],
  );
  const tools = expectGroup(
    "Zoom",
    "toolbar",
    { orientation: "horizontal", wrap: false, activation: "manual" },
    [
      ["Zoom out", false, true],
      ["Actual size", false, true],
      ["Zoom in", false, true],
    ],
  );

  const within = (id: number, ancestors: readonly number[]) => {
    for (let node: number | undefined = id; node !== undefined; )
      if (ancestors.includes(node)) return true;
      else node = parents.get(node);
    return false;
  };
  // A press re-renders the whole card. Only the old and new item subtrees are
  // patched, plus the one status line; every other group stays silent.
  const select = (
    members: readonly number[],
    from: number,
    to: number,
    status: string,
  ) => {
    const count = runtime.batches.length;
    runtime.press(members[to] ?? -1);
    expect(runtime.batches).toHaveLength(count + 1);
    const ops = runtime.batches.at(-1)?.ops ?? [];
    const changed = [members[from] ?? -1, members[to] ?? -1];
    const patched = ops.flatMap((operation) =>
      operation.op === "patch" ? [operation.id] : [],
    );
    for (const item of changed)
      expect(patched.filter((id) => within(id, [item])).length).toBeGreaterThan(
        0,
      );
    for (const id of patched) expect(within(id, changed)).toBe(true);
    expect(ops.filter((operation) => operation.op !== "patch")).toEqual([
      expect.objectContaining({ op: "text", text: status }),
    ]);
    expect(
      ops.find(
        (operation) => operation.op === "patch" && operation.id === changed[1],
      ),
    ).toMatchObject({
      props: { accessibility: { set: { state: { checked: true } } } },
    });
  };
  select(density, 0, 1, "Density: Regular · Layout: List");
  select(layout, 0, 1, "Density: Regular · Layout: Grid");
  select(shipping, 0, 2, "Shipping: Overnight · Alignment: Left");
  select(alignment, 0, 1, "Shipping: Overnight · Alignment: Center");

  // Pressing a selected item or a disabled one asks for nothing.
  const count = runtime.batches.length;
  runtime.press(density[1] ?? -1);
  runtime.press(density[3] ?? -1);
  runtime.press(alignment[3] ?? -1);
  expect(runtime.batches).toHaveLength(count);

  // A toolbar press changes only the status text; repeating it re-renders the
  // card, every group included, with equal declarations and sends nothing.
  runtime.press(tools[1] ?? -1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    expect.objectContaining({ op: "text", text: "Last tool: Actual size" }),
  ]);
  runtime.press(tools[1] ?? -1);
  expect(runtime.batches).toHaveLength(count + 1);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery File drop targets update independently, preview handles and report load failures", () => {
  const runtime = galleryRuntime();
  const mounted = runtime.batches[0];
  const labelled = (label: string) =>
    findCreated(
      mounted,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
  const outer = labelled("Outer file drop zone");
  const inner = labelled("Inner file drop zone");
  const nodes = createdProps(mounted);
  for (const node of [outer, inner]) {
    expect(nodes.get(node)).toMatchObject({
      drop: { files: true },
      drop_style: { border_color: [230, 119, 0, 255] },
    });
    expect(
      ((nodes.get(node)?.drop_style ?? {}) as Props).background,
    ).toBeDefined();
  }
  const drop = {
    node: inner,
    kind: "drop_files" as const,
    priority: "discrete" as const,
    x: 10,
    y: 20,
    total: 4,
    files: [
      { name: "photo.png", handle: 7, path: null },
      { name: "notes.txt", handle: 8, path: null },
    ],
  };
  runtime.event(drop);
  expect(runtime.batches).toHaveLength(2);
  const dropped = runtime.batches[1];
  expect(JSON.stringify(dropped)).toContain(
    "Inner: photo.png, notes.txt · total: 4 · 2 more not shown",
  );
  expect(JSON.stringify(dropped)).not.toContain("Outer:");
  const image = findCreated(
    dropped,
    (props) =>
      (props.source as { value?: { dropped?: number } } | undefined)?.value
        ?.dropped === 7,
  );
  const request = (
    createdProps(dropped).get(image)?.source as { request?: number } | undefined
  )?.request;
  if (request === undefined) throw new Error("Missing image request");
  runtime.event({
    node: image,
    kind: "image_error",
    request,
    code: "unsupported_format",
    priority: "default",
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Preview error: unsupported_format",
  );
  runtime.event({
    ...drop,
    node: outer,
    files: [{ name: "next.jpg", handle: 9, path: null }],
    total: 1,
  });
  const next = runtime.batches.at(-1);
  expect(JSON.stringify(next)).toContain("Outer: next.jpg · total: 1");
  expect(JSON.stringify(next)).not.toContain("Inner:");
  expect(JSON.stringify(next)).toContain('"dropped":9');
  expect(JSON.stringify(next)).toContain(
    "Preview: first file in the last drop",
  );
  // A fresh event record re-renders the card with identical declarations.
  const count = runtime.batches.length;
  runtime.event({
    ...drop,
    node: outer,
    files: [{ name: "next.jpg", handle: 9, path: null }],
    total: 1,
  });
  expect(runtime.batches).toHaveLength(count);
  runtime.event({ ...drop, node: inner, files: [], total: 0 });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Inner: none · total: 0",
  );
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({
      op: "remove",
      child: findCreated(
        next,
        (props) =>
          (props.source as { value?: { dropped?: number } } | undefined)?.value
            ?.dropped === 9,
      ),
    }),
  );
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery Reorder applies pointer and keyboard moves and unchanged rendering sends nothing", () => {
  const runtime = galleryRuntime();
  const mounted = runtime.batches[0];
  const nodes = createdProps(mounted);
  const lists = [...nodes].filter(
    ([, props]) => (props.list as { reorder?: boolean } | undefined)?.reorder,
  );
  expect(lists).toHaveLength(2);
  for (const [list, props] of lists) {
    expect(props.list).toMatchObject({ reorder: true });
    const reservoir = mounted?.ops.find(
      (op) => op.op === "list_rows" && op.id === list,
    );
    const windowed = reservoir?.op === "list_rows";
    if (windowed) expect(reservoir.count).toBe(10_000);
    const rows =
      mounted?.ops.flatMap((op) =>
        (op.op === "append" || op.op === "insert") && op.parent === list
          ? [op.child]
          : [],
      ) ?? [];
    expect(rows).toHaveLength(windowed ? 12 : 8);
    const row = rows[0];
    if (row === undefined) throw new Error("Missing gallery reorder row");
    const content = mounted?.ops.find(
      (op) => op.op === "append" && op.parent === row,
    );
    if (content?.op !== "append") throw new Error("Missing focusable content");
    expect(nodes.get(content.child)).toMatchObject({ focusable: true });
    const before = runtime.batches.length;
    const event = {
      node: list,
      row,
      kind: "reorder" as const,
      from: 0,
      to: 2,
      input: "pointer" as const,
      priority: "discrete" as const,
    };
    runtime.event(event);
    expect(runtime.batches).toHaveLength(before + 1);
    const moved = runtime.batches.at(-1);
    const structural = moved?.ops.filter(
      (op) => op.op === "insert" || op.op === "remove",
    );
    expect(structural).toEqual([
      { op: "remove", parent: list, child: row },
      { op: "insert", parent: list, child: row, before: rows[3] },
    ]);
    expect(JSON.stringify(moved)).toContain(
      `Last reorder: ${windowed ? "windowed" : "short"} {from: 0, to: 2, input: pointer}`,
    );
    expect(
      moved?.ops.some((op) => op.op === "create" || op.op === "destroy"),
    ).toBe(false);
    // Identity at the old index is stale after the committed move.
    runtime.event(event);
    expect(runtime.batches).toHaveLength(before + 1);
    if (windowed) continue;
    // Keyboard moves are always one step (Option+Up here): row goes from 2 to 1.
    runtime.event({ ...event, from: 2, to: 1, input: "keyboard" });
    expect(JSON.stringify(runtime.batches.at(-1))).toContain(
      "Moved to position 2 of",
    );
    // React may place the intervening sibling on a backward move. Apply its
    // structural operations to verify the committed application order.
    const order = [...rows.slice(1, 3), row, ...rows.slice(3)];
    for (const op of runtime.batches.at(-1)?.ops ?? []) {
      if (op.op === "remove" && op.parent === list)
        order.splice(order.indexOf(op.child), 1);
      if (op.op === "insert" && op.parent === list)
        order.splice(order.indexOf(op.before), 0, op.child);
    }
    expect(order).toEqual([rows[1], row, rows[2], ...rows.slice(3)]);
  }
  const rerender = findCreated(
    mounted,
    (props) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Re-render reorder",
  );
  const count = runtime.batches.length;
  runtime.press(rerender);
  runtime.press(rerender);
  expect(runtime.batches).toHaveLength(count);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});
