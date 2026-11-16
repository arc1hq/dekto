import { readFileSync, writeFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { Host } from "./host.js";
import type { MenuBarSpec } from "./menu-bar.js";
import { type Batch, type MenuItem, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

const compiled = await build({
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `
      import {createElement as h, StrictMode, useState} from 'react';
      import {createRoot, useMenuBar, useWindowTitle, Text} from './index.ts';
      const roots=[createRoot(0),createRoot(1)];
      let selected=[];
      function Owner({name,checked=false,text=false,callback='ok',title=false,edited=false,spec}) {
        const [clicked,setClicked]=useState(false);
        if(title) useWindowTitle(name,{edited});
        else useMenuBar(spec ?? {menus:[{label:'File',items:[
          {id:'item',label:name,checked:checked||clicked,shortcut:'shift+cmd+n',onSelect:()=>{
            if(callback==='throw') throw new Error('menu failure');
            selected.push(callback); setClicked(true);
          }}, {type:'separator'}, {role:'close'}, {label:'More',items:[]} ]},'edit','window']});
        return text ? h(Text,null,String(checked||clicked)) : null;
      }
      globalThis.api={
        show(owners=[{name:'A'}],strict=false,root=0){
          const children=owners.map(props=>h(Owner,{...props,key:props.name}));
          roots[root].render(strict ? h(StrictMode,null,children) : children);
        },
        selected(){return selected},
        unmount(){roots[0].unmount()}
      };
    `,
  },
  bundle: true,
  write: false,
  format: "iife",
  platform: "node",
  define: { "process.env.NODE_ENV": '"development"' },
});
const code = compiled.outputFiles[0]?.text;
if (!code) throw new Error("Missing scroll test bundle");

function runtime() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  let listener: Parameters<Host["listen"]>[0] | undefined;
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  const schedule = (callback: () => void) => {
    tasks.set(++nextTask, callback);
    return nextTask;
  };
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
      roots: [0, 1],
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
      listener = handlers;
    },
  };
  const context = runInNewContext(`${code}; globalThis`, {
    __tansy: host,
    console: {
      ...console,
      warn: (...args: unknown[]) => warnings.push(args),
      error: (...args: unknown[]) => errors.push(args),
    },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  }) as {
    api: {
      show(
        owners?: {
          name: string;
          spec?: MenuBarSpec;
          checked?: boolean;
          text?: boolean;
          callback?: string;
          title?: boolean;
          edited?: boolean;
        }[],
        strict?: boolean,
        root?: number,
      ): void;
      selected(): string[];
      unmount(): void;
    };
  };
  function drain() {
    let iterations = 0;
    while (tasks.size) {
      if (++iterations > 1000) throw new Error("Unsettled scroll scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  return {
    ...context.api,
    batches,
    errors,
    warnings,
    drain,
    select(item: number, node = 0) {
      listener?.event({
        node,
        kind: "menu_select",
        item,
        priority: "discrete",
      });
    },
  };
}

function menuOp(result: ReturnType<typeof runtime>) {
  const op = result.batches.at(-1)?.ops.find((op) => op.op === "menu_bar");
  if (op?.op !== "menu_bar") throw new Error("Missing menu op");
  return op;
}
function token(result: ReturnType<typeof runtime>): number {
  const menu = menuOp(result).menu?.menus[0];
  const item: MenuItem | undefined =
    menu && "items" in menu ? menu.items[0] : undefined;
  if (!item || !("item" in item)) throw new Error("Missing menu item");
  return item.item;
}
function mounted() {
  const result = runtime();
  result.show();
  result.drain();
  return result;
}

test("menu-only commits, canonical equality, latest callback and golden", () => {
  const result = mounted();
  expect(result.batches).toHaveLength(1);
  expect(result.batches[0]?.ops).toHaveLength(1);
  const firstToken = token(result);
  result.show([{ name: "A", callback: "latest", checked: false }]);
  result.drain();
  expect(result.batches).toHaveLength(1);
  result.select(firstToken);
  expect(result.selected()).toEqual(["latest"]);
  expect(result.batches).toHaveLength(2);
  result.show([{ name: "A", title: true }]);
  result.drain();
  result.unmount();
  result.drain();
  const path = new URL(
    "../../../fixtures/reconciler/window-hooks.json",
    import.meta.url,
  );
  const actual = `${JSON.stringify({ scenario: "window-hooks", roots: [0], batches: result.batches }, null, 2)}\n`;
  if (process.env.UPDATE_GOLDENS === "1") writeFileSync(path, actual);
  expect(JSON.parse(actual)).toEqual(JSON.parse(readFileSync(path, "utf8")));
});

test("checkmark and host update share one batch; stale tokens drop", () => {
  const result = runtime();
  result.show([{ name: "A", text: true }]);
  result.drain();
  const old = token(result);
  result.select(old);
  expect(result.batches).toHaveLength(2);
  expect(result.batches[1]?.ops.map((op) => op.op).sort()).toEqual([
    "menu_bar",
    "text",
  ]);
  result.select(old);
  expect(result.selected()).toEqual(["ok"]);
  result.select(token(result), 1);
  expect(result.selected()).toEqual(["ok"]);
});

test("owner stack preserves mount order through updates and falls back to null", () => {
  const result = mounted();
  result.show([{ name: "A" }, { name: "B" }]);
  result.drain();
  const b = token(result);
  expect(result.warnings).toHaveLength(1);
  result.show([{ name: "A", checked: true }, { name: "B" }]);
  result.drain();
  expect(token(result)).toBe(b);
  result.show([{ name: "A", checked: true }]);
  result.drain();
  expect(token(result)).not.toBe(b);
  result.select(b);
  expect(result.selected()).toEqual([]);
  result.unmount();
  result.drain();
  expect(menuOp(result).menu).toBeNull();
});

test("many declarations and remounts never reuse a session token", () => {
  const result = mounted();
  const seen = new Set([token(result)]);
  for (let index = 0; index < 100; index++) {
    result.show([{ name: `owner${index}` }]);
    result.drain();
    const current = token(result);
    expect(seen.has(current)).toBe(false);
    seen.add(current);
  }
  result.show([{ name: "other" }], false, 1);
  result.drain();
  expect(seen.has(token(result))).toBe(false);
});

test("StrictMode leaves one owner and unmount restores defaults", () => {
  const result = runtime();
  result.show([{ name: "A" }], true);
  result.drain();
  expect(result.warnings).toEqual([]);
  expect(result.batches).toHaveLength(1);
  result.unmount();
  result.drain();
  expect(menuOp(result).menu).toBeNull();
});

test("window title equality, edited updates, ownership and final clear", () => {
  const result = runtime();
  const show = (owners: { name: string; edited?: boolean }[]) => {
    result.show(owners.map((owner) => ({ ...owner, title: true })));
    result.drain();
  };
  show([{ name: "A" }]);
  show([{ name: "A", edited: false }]);
  expect(result.batches).toHaveLength(1);
  show([{ name: "A", edited: true }]);
  expect(result.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: "A", edited: true },
  ]);
  show([{ name: "A", edited: true }, { name: "B" }]);
  expect(result.warnings).toHaveLength(1);
  show([{ name: "A", edited: true }]);
  expect(result.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: "A", edited: true },
  ]);
  show([]);
  expect(result.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: null, edited: false },
  ]);
});

test("throwing onSelect reports through the ordinary event error path", () => {
  const result = runtime();
  result.show([{ name: "A", callback: "throw" }]);
  result.drain();
  result.select(token(result));
  expect(result.errors[0]?.[0]).toBe("Tansy event handler failed");
});

test("production hooks add at most 1.5 KiB gzip and contain no owner warning", async () => {
  async function bundle(include: boolean) {
    const result = await build({
      stdin: {
        resolveDir: new URL(".", import.meta.url).pathname,
        contents: include
          ? "export * from './index.ts'"
          : "export * from './index.ts'",
      },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      minify: true,
      define: { "process.env.NODE_ENV": '"production"' },
      plugins: include
        ? []
        : [
            {
              name: "omit-hooks",
              setup(builder) {
                builder.onLoad({ filter: /menu-bar\.ts$/ }, () => ({
                  contents:
                    "export const WindowDeclarationsContext={}; export const createWindowDeclarations=()=>({flush(){}}); export const useMenuBar=()=>{}; export const useWindowTitle=()=>{};",
                  loader: "ts",
                }));
              },
            },
          ],
    });
    const output = result.outputFiles[0]?.text;
    if (!output) throw new Error("Missing production bundle");
    return output;
  }
  const full = await bundle(true),
    baseline = await bundle(false);
  expect(full).not.toContain("multiple mounted owners");
  const added = gzipSync(full).length - gzipSync(baseline).length;
  console.log(
    `Window hooks public entry gzip: full=${gzipSync(full).length}, stub=${gzipSync(baseline).length}, added=${added}`,
  );
  expect(added).toBeLessThanOrEqual(1536);
});

test("app items and nested commands retain the right handlers and canonical shortcuts", () => {
  const result = runtime();
  const selected: string[] = [];
  const spec: MenuBarSpec = {
    appItems: [{ label: "Settings", onSelect: () => selected.push("app") }],
    menus: [
      {
        label: "File",
        items: [
          {
            label: "More",
            items: [
              {
                label: "Nested",
                shortcut: "shift+cmd+n",
                onSelect: () => selected.push("nested"),
              },
            ],
          },
        ],
      },
    ],
  };
  result.show([{ name: "A", spec }]);
  result.drain();
  const menu = menuOp(result).menu;
  if (!menu) throw new Error("Missing menu");
  const app = menu.app_items[0];
  const top = menu.menus[0];
  const submenu = top && "items" in top ? top.items[0] : undefined;
  const nested = submenu && "items" in submenu ? submenu.items[0] : undefined;
  if (!app || !("item" in app) || !nested || !("item" in nested))
    throw new Error("Missing commands");
  expect(nested.shortcut).toEqual({ key: "n", mods: ["cmd", "shift"] });
  result.select(app.item);
  result.select(nested.item);
  expect(selected).toEqual(["app", "nested"]);
  result.show([
    {
      name: "A",
      spec: {
        ...spec,
        menus: [
          {
            label: "File",
            items: [
              {
                label: "More",
                items: [
                  {
                    label: "Nested",
                    shortcut: "cmd+shift+n",
                    onSelect: () => {},
                  },
                ],
              },
            ],
          },
        ],
      },
    },
  ]);
  result.drain();
  expect(result.batches).toHaveLength(1);
});

test("title and menu declarations share the host commit, with StrictMode cleanup", () => {
  const result = runtime();
  result.show(
    [
      { name: "menu", text: true },
      { name: "title", title: true },
    ],
    true,
  );
  result.drain();
  expect(result.batches).toHaveLength(1);
  expect(
    result.batches[0]?.ops.filter(
      (op) => op.op === "window" || op.op === "menu_bar",
    ),
  ).toHaveLength(2);
  expect(result.warnings).toEqual([]);
  result.unmount();
  result.drain();
  expect(result.batches.at(-1)?.ops).toContainEqual({
    op: "window",
    root: 0,
    title: null,
    edited: false,
  });
});

test.each(["cmd+cmd+n", "meta+n"])(
  "invalid shortcut %s fails before emission",
  (shortcut) => {
    const result = runtime();
    result.show([
      {
        name: "A",
        spec: { appItems: [{ label: "Bad", shortcut, onSelect() {} }] },
      },
    ]);
    result.drain();
    expect(result.errors.length).toBeGreaterThan(0);
    expect(result.batches).toEqual([]);
  },
);

test.each(["depth", "items", "menus"])(
  "hook bounds %s before recursive traversal or emission",
  (bound) => {
    let spec: MenuBarSpec;
    if (bound === "items")
      spec = {
        appItems: Array.from({ length: 1001 }, () => ({
          type: "separator" as const,
        })),
      };
    else if (bound === "menus")
      spec = { menus: Array.from({ length: 17 }, () => "edit" as const) };
    else {
      let items: import("./menu-bar.js").MenuBarItem[] = [];
      for (let depth = 0; depth < 50; depth++)
        items = [{ label: "Nested", items }];
      spec = { appItems: items };
    }
    const result = runtime();
    result.show([{ name: "A", spec }]);
    result.drain();
    expect(result.errors.length).toBeGreaterThan(0);
    expect(result.batches).toEqual([]);
  },
);

test("a scheduled render cannot publish callbacks before commit", () => {
  const result = mounted();
  const committedToken = token(result);
  result.show([{ name: "A", callback: "pending" }]);
  result.select(committedToken);
  expect(result.selected()).toEqual(["ok"]);
  result.drain();
});

test("explicitly empty title is declared before final unmount restores launch title", () => {
  const result = runtime();
  result.show([{ name: "", title: true }]);
  result.drain();
  expect(result.batches.at(-1)?.ops).toContainEqual({
    op: "window",
    root: 0,
    title: "",
    edited: false,
  });
  result.unmount();
  result.drain();
  expect(result.batches.at(-1)?.ops).toContainEqual({
    op: "window",
    root: 0,
    title: null,
    edited: false,
  });
});
