import { readFileSync, writeFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { Host } from "./host.js";
import type { ListHandle } from "./list.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

const compiled = await build({
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `
      import {createElement as h, createRef, Activity, useEffect, useLayoutEffect} from 'react';
      import {createRoot, List, SectionList, Text} from './index.ts';
      const root=createRoot(0), ref=createRef();
      let saved, renders=0;
      const renderItem=({item})=>{renders++; return h(Text,null,item)};
      function Effects({effect}) {
        useLayoutEffect(()=>{if(effect==='layout') ref.current.scrollToEnd()},[effect]);
        useEffect(()=>{if(effect==='passive') ref.current.scrollToEnd()},[effect]);
        return null;
      }
      globalThis.api={
        show(data=['a','b'],options={}) {
          const {section,mode='visible',effect,...rest}=options;
          const props={ref,keyExtractor:String,renderItem,itemExtent:40,...rest};
          root.render(h(Activity,{mode},section
            ? h(SectionList,{...props,sections:[{key:'section',data}],renderSectionHeader:()=>null})
            : h(List,{...props,data}), h(Effects,{effect})));
        },
        call(method,params){(ref.current ?? saved)[method](params)},
        save(){saved=ref.current},
        current(){return ref.current},
        renders(){return renders},
        unmount(){root.unmount()}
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
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  const schedule = (callback: () => void) => {
    tasks.set(++nextTask, callback);
    return nextTask;
  };
  const host: Host = {
    startup: { version: PROTOCOL_VERSION, roots: [0] },
    acknowledge() {},
    caught(error) {
      throw error;
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen() {},
  };
  const context = runInNewContext(`${code}; globalThis`, {
    __tansy: host,
    console: { ...console, error: (...args: unknown[]) => errors.push(args) },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  }) as {
    api: {
      show(data?: string[], options?: object): void;
      call(method: keyof ListHandle, params?: object): void;
      save(): void;
      current(): ListHandle | null;
      renders(): number;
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
  return { ...context.api, batches, errors, drain };
}

function mounted(options: object = {}, data?: string[]) {
  const result = runtime();
  result.show(data, options);
  result.drain();
  return result;
}

test("scroll-only commit is one op, unchanged render sends nothing (golden)", () => {
  const result = mounted();
  result.call("scrollToIndex", { index: 1, viewPosition: 0.5, viewOffset: -8 });
  result.drain();
  expect(result.batches).toHaveLength(2);
  expect(result.batches[1]?.ops).toEqual([
    {
      op: "scroll_list",
      id: 65536,
      index: 1,
      view_position: 0.5,
      view_offset: -8,
    },
  ]);
  result.show();
  result.drain();
  expect(result.batches).toHaveLength(2);
  result.show(["a", "b", "c"]);
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches).toHaveLength(3);
  expect(result.batches[2]?.ops.at(-1)).toEqual({
    op: "scroll_list",
    id: 65536,
    end: true,
  });
  result.call("scrollToIndex", { index: 0 });
  result.call("scrollToOffset", { offset: 100 });
  result.drain();
  expect(result.batches[3]?.ops).toEqual([
    { op: "scroll_list", id: 65536, offset: 100 },
  ]);
  result.save();
  result.unmount();
  result.drain();
  const committed = result.batches.length;
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches).toHaveLength(committed);
  const golden = {
    scenario: "list-scroll",
    roots: [0],
    batches: result.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/list-scroll.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});

test("latest call wins without rendering any of 10,000 rows, including repeated requests", () => {
  const result = mounted(
    {},
    Array.from({ length: 10000 }, (_, index) => String(index)),
  );
  const renders = result.renders();
  result.call("scrollToIndex", { index: 9999 });
  result.call("scrollToOffset", { offset: 1000 });
  result.drain();
  expect(result.renders()).toBe(renders);
  expect(result.batches[1]?.ops).toEqual([
    { op: "scroll_list", id: 65536, offset: 1000 },
  ]);
  result.call("scrollToOffset", { offset: 1000 });
  result.drain();
  expect(result.batches[2]?.ops).toEqual(result.batches[1]?.ops);
});

test("append and end share one commit with scroll last", () => {
  const result = mounted({ windowed: true });
  result.show(["a", "b", "c"], { windowed: true });
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches).toHaveLength(2);
  expect(
    result.batches[1]?.ops.some(
      (op) => op.op === "list_rows" && op.count === 3,
    ),
  ).toBe(true);
  expect(result.batches[1]?.ops.at(-1)).toEqual({
    op: "scroll_list",
    id: 65536,
    end: true,
  });
});

for (const effect of ["layout", "passive"])
  test(`${effect} effect can scroll`, () => {
    const result = mounted({ effect });
    expect(
      result.batches
        .flatMap((batch) => batch.ops)
        .filter((op) => op.op === "scroll_list"),
    ).toEqual([{ op: "scroll_list", id: 65536, end: true }]);
    expect(result.errors).toEqual([]);
  });

test("stashed handle after unmount is inert and React clears ref", () => {
  const result = mounted();
  result.save();
  result.unmount();
  result.drain();
  const count = result.batches.length;
  expect(result.current()).toBeNull();
  result.call("scrollToEnd");
  result.call("scrollToIndex", { index: -1 });
  result.call("scrollToOffset", { offset: -1 });
  result.drain();
  expect(result.batches).toHaveLength(count);
});

test("destroy in the requested commit drops the command", () => {
  const result = mounted();
  result.call("scrollToEnd");
  result.unmount();
  result.drain();
  expect(
    result.batches
      .flatMap((batch) => batch.ops)
      .filter((op) => op.op === "scroll_list"),
  ).toEqual([]);
});

test("shrink between call and commit drops the index with one diagnostic", () => {
  const result = mounted();
  result.call("scrollToIndex", { index: 1 });
  result.show(["a"]);
  result.drain();
  expect(
    result.batches
      .flatMap((batch) => batch.ops)
      .filter((op) => op.op === "scroll_list"),
  ).toEqual([]);
  expect(result.errors).toHaveLength(1);
});

test("windowed mode remount rebinds the same handle to the new native list", () => {
  const result = mounted();
  const handle = result.current();
  result.show(undefined, { windowed: true });
  result.call("scrollToEnd");
  result.drain();
  const created = result.batches[1]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  if (created?.op !== "create") throw new Error("Missing replacement list");
  expect(result.current()).toBe(handle);
  expect(result.batches[1]?.ops.at(-1)).toEqual({
    op: "scroll_list",
    id: created.id,
    end: true,
  });
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches[2]?.ops).toEqual([
    { op: "scroll_list", id: created.id, end: true },
  ]);
  result.show(undefined, { windowed: false });
  result.call("scrollToEnd");
  result.drain();
  const recreated = result.batches[3]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  if (recreated?.op !== "create") throw new Error("Missing replacement list");
  expect(result.batches[3]?.ops.at(-1)).toEqual({
    op: "scroll_list",
    id: recreated.id,
    end: true,
  });
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches[4]?.ops).toEqual([
    { op: "scroll_list", id: recreated.id, end: true },
  ]);
});

test("hidden Activity retains a saved handle and sends its request", () => {
  const result = mounted();
  result.save();
  result.show(undefined, { mode: "hidden" });
  result.drain();
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches.at(-1)?.ops).toEqual([
    { op: "scroll_list", id: 65536, end: true },
  ]);
});

test("SectionList inherits flat row scrolling including decoration rows", () => {
  const result = mounted({ section: true });
  result.call("scrollToIndex", { index: 2 });
  result.drain();
  expect(result.batches.at(-1)?.ops).toEqual([
    {
      op: "scroll_list",
      id: 65536,
      index: 2,
      view_position: 0,
      view_offset: 0,
    },
  ]);
});

for (const index of [-1, 1.5, NaN, Infinity, Number.MAX_SAFE_INTEGER + 1, "1"])
  test(`rejects index ${index}`, () => {
    const result = mounted();
    expect(() => result.call("scrollToIndex", { index })).toThrow(/index/);
    result.drain();
    expect(result.batches).toHaveLength(1);
  });
for (const data of [[], ["a"]])
  test(`rejects out of range for ${data.length} rows`, () => {
    const result = mounted({}, data);
    expect(() => result.call("scrollToIndex", { index: data.length })).toThrow(
      /out of range: requested index/,
    );
  });
for (const [field, values] of Object.entries({
  viewPosition: [-1, 2, NaN, Infinity, null, "0"],
  viewOffset: [NaN, Infinity, 2 ** 24 + 1, -(2 ** 24 + 1), null, "0"],
  offset: [-0.5, NaN, Infinity, 2 ** 50 + 1, null, "0"],
})) {
  for (const value of values)
    test(`rejects ${field} ${value}`, () => {
      const result = mounted();
      expect(() =>
        result.call(field === "offset" ? "scrollToOffset" : "scrollToIndex", {
          index: 0,
          [field]: value,
        }),
      ).toThrow(new RegExp(field));
      result.drain();
      expect(result.batches).toHaveLength(1);
    });
}
for (const method of [
  "scrollToIndex",
  "scrollToOffset",
  "scrollToEnd",
] as const)
  test(`${method} rejects animation`, () => {
    const result = mounted();
    expect(() =>
      result.call(method, { index: 0, offset: 0, animated: true }),
    ).toThrow(/animated scrolling is not supported/);
    result.drain();
    expect(result.batches).toHaveLength(1);
  });

test("accepts inclusive numeric bounds, false animation and ignores extra keys", () => {
  const result = mounted();
  for (const viewPosition of [0, 1])
    for (const viewOffset of [-(2 ** 24), 2 ** 24]) {
      result.call("scrollToIndex", {
        index: 0,
        viewPosition,
        viewOffset,
        animated: false,
        extra: 1,
      });
      result.drain();
      expect(result.batches.at(-1)?.ops).toEqual([
        {
          op: "scroll_list",
          id: 65536,
          index: 0,
          view_position: viewPosition,
          view_offset: viewOffset,
        },
      ]);
    }
  for (const offset of [-0, 2 ** 50]) {
    result.call("scrollToOffset", { offset, animated: false });
    result.drain();
  }
  expect(result.errors).toEqual([]);
});
