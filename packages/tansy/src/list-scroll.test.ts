import { readFileSync, writeFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { Host } from "./host.js";
import type { SectionListHandle as ListHandle } from "./list.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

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
          const {section,sections,header=true,footer=false,separator=false,mode='visible',effect,...rest}=options;
          const props={ref,keyExtractor:String,renderItem,itemExtent:40,...rest};
          root.render(h(Activity,{mode},section
            ? h(SectionList,{...props,sections:sections ?? [{key:'section',data}],...(header ? {renderSectionHeader:()=>null}:{}),...(footer ? {renderSectionFooter:()=>null}:{}),...(separator ? {SectionSeparatorComponent:()=>null}:{})})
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
  result.show(["a", "b"], {
    key: "initial",
    initialScrollIndex: 1,
    windowed: true,
  });
  result.drain();
  expect(result.batches.at(-1)?.ops.at(-1)).toMatchObject({
    op: "scroll_list",
    index: 1,
  });
  result.show([], { key: "load", initialScrollIndex: 1, windowed: true });
  result.drain();
  expect(result.batches.at(-1)?.ops.some((op) => op.op === "scroll_list")).toBe(
    false,
  );
  result.show(["a", "b"], {
    key: "load",
    initialScrollIndex: 1,
    windowed: true,
  });
  result.drain();
  expect(result.batches.at(-1)?.ops.at(-1)).toMatchObject({
    op: "scroll_list",
    index: 1,
  });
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

for (const windowed of [false, true]) {
  test(`ref and initial-index toggles preserve the mounted list (${windowed})`, () => {
    const result = mounted({ windowed, ref: undefined });
    result.show(undefined, { windowed, initialScrollIndex: 1 });
    result.drain();
    expect(result.current()).not.toBeNull();
    result.call("scrollToEnd");
    result.drain();
    result.show(undefined, { windowed, ref: undefined });
    result.drain();
    result.show(undefined, { windowed, initialScrollIndex: 999 });
    result.drain();
    expect(result.batches.slice(1).flatMap((batch) => batch.ops)).toEqual([
      { op: "scroll_list", id: 65536, end: true },
    ]);
  });
  for (const section of [false, true]) {
    test(`initial index creating commit and once-only (${windowed}, section ${section})`, () => {
      const result = mounted({
        windowed,
        section,
        initialScrollIndex: 1,
        initialNumToRender: 1,
      });
      expect(result.batches).toHaveLength(1);
      const ops = result.batches[0]?.ops;
      expect(ops?.at(-1)).toEqual({
        op: "scroll_list",
        id: 65536,
        index: 1,
        view_position: 0,
        view_offset: 0,
      });
      if (windowed)
        expect(ops?.find((op) => op.op === "list_rows")).toMatchObject({
          mounted: [
            ...(section ? [{ start: 0, count: 1 }] : []),
            { start: 1, count: 1 },
          ],
        });
      result.show(undefined, { windowed, section, initialScrollIndex: 999 });
      result.drain();
      expect(result.batches).toHaveLength(1);
      result.show([], { windowed, section, initialScrollIndex: 999 });
      result.drain();
      result.show(undefined, { windowed, section, initialScrollIndex: 999 });
      result.drain();
      expect(
        result.batches
          .flatMap((batch) => batch.ops)
          .filter((op) => op.op === "scroll_list"),
      ).toHaveLength(1);
    });
  }
  test(`load-then-show consumes latest unconsumed index (${windowed})`, () => {
    const result = mounted(
      { windowed, initialScrollIndex: 100, hidden: true },
      [],
    );
    expect(result.batches[0]?.ops.some((op) => op.op === "scroll_list")).toBe(
      false,
    );
    result.show(["a", "b", "c"], {
      windowed,
      initialScrollIndex: 2,
      initialNumToRender: 1,
    });
    result.drain();
    expect(result.batches).toHaveLength(2);
    expect(result.batches[1]?.ops.at(-1)).toEqual({
      op: "scroll_list",
      id: 65536,
      index: 2,
      view_position: 0,
      view_offset: 0,
    });
    if (windowed)
      expect(
        result.batches[1]?.ops.find((op) => op.op === "list_rows"),
      ).toMatchObject({ mounted: [{ start: 2, count: 1 }] });
  });
}
for (const initialScrollIndex of [
  -1,
  1.5,
  NaN,
  Infinity,
  Number.MAX_SAFE_INTEGER + 1,
  "1",
  null,
])
  test(`initial index rejects ${initialScrollIndex}`, () => {
    const result = runtime();
    expect(() => {
      result.show(undefined, { initialScrollIndex });
      result.drain();
    }).toThrow(/initialScrollIndex must/);
    expect(result.batches).toEqual([]);
  });
test("initial index out of range throws at render with data", () => {
  const result = runtime();
  expect(() => {
    result.show(undefined, { initialScrollIndex: 2 });
    result.drain();
  }).toThrow(/initialScrollIndex out of range/);
  expect(result.batches).toEqual([]);
});
for (const header of [false, true])
  for (const footer of [false, true])
    for (const separator of [false, true])
      test(`section location mapping ${header}/${footer}/${separator}`, () => {
        const result = mounted({
          section: true,
          header,
          footer,
          separator,
          sections: [
            { key: "a", data: ["a", "b"] },
            { key: "b", data: ["c", "d"] },
          ],
        });
        const renders = result.renders();
        result.call("scrollToLocation", {
          sectionIndex: 1,
          itemIndex: 1,
          viewPosition: 0.5,
          viewOffset: -8,
        });
        result.drain();
        expect(result.renders()).toBe(renders);
        const leading = Number(header) + Number(separator);
        expect(result.batches.at(-1)?.ops).toEqual([
          {
            op: "scroll_list",
            id: 65536,
            index:
              2 + leading + Number(footer) + Number(separator) + leading + 1,
            view_position: 0.5,
            view_offset: -8,
          },
        ]);
      });
for (const options of [
  { header: true },
  { header: false, separator: true },
  { header: false, footer: true },
])
  test(`empty section targets its first row ${JSON.stringify(options)}`, () => {
    const result = mounted({ section: true, ...options }, []);
    result.call("scrollToLocation", { sectionIndex: 0 });
    result.drain();
    expect(result.batches.at(-1)?.ops).toEqual([
      {
        op: "scroll_list",
        id: 65536,
        index: 0,
        view_position: 0,
        view_offset: 0,
      },
    ]);
  });
for (const params of [
  { sectionIndex: -1 },
  { sectionIndex: 0.5 },
  { sectionIndex: "0" },
  { sectionIndex: NaN },
  { sectionIndex: Infinity },
  { sectionIndex: 2 ** 53 },
  { sectionIndex: 0, itemIndex: -1 },
  { sectionIndex: 0, itemIndex: 1.5 },
  { sectionIndex: 0, itemIndex: null },
  { sectionIndex: 0, itemIndex: NaN },
])
  test(`location rejects noninteger coordinates ${JSON.stringify(params)}`, () => {
    const result = mounted({ section: true });
    expect(() => result.call("scrollToLocation", params)).toThrow(
      /non-negative safe integers/,
    );
  });
for (const params of [{ sectionIndex: 1 }, { sectionIndex: 0, itemIndex: 2 }])
  test(`location rejects out of range ${JSON.stringify(params)}`, () => {
    const result = mounted({ section: true });
    expect(() => result.call("scrollToLocation", params)).toThrow(
      /out of range/,
    );
  });
test("empty section with no rows rejects location", () => {
  const result = mounted({ section: true, header: false }, []);
  expect(() => result.call("scrollToLocation", { sectionIndex: 0 })).toThrow(
    /out of range/,
  );
});
for (const params of [
  { viewPosition: 2 },
  { viewOffset: Infinity },
  { animated: true },
])
  test(`location validates common options ${JSON.stringify(params)}`, () => {
    const result = mounted({ section: true });
    expect(() =>
      result.call("scrollToLocation", { sectionIndex: 0, ...params }),
    ).toThrow();
  });
test("location resolves against the committing section index and coalesces with flat methods", () => {
  const result = mounted({
    section: true,
    sections: [
      { key: "a", data: ["a"] },
      { key: "b", data: ["b"] },
    ],
  });
  result.call("scrollToLocation", { sectionIndex: 1 });
  result.show(undefined, {
    section: true,
    sections: [
      { key: "a", data: ["a", "x"] },
      { key: "b", data: ["b"] },
    ],
  });
  result.drain();
  expect(result.batches.at(-1)?.ops.at(-1)).toMatchObject({
    op: "scroll_list",
    index: 4,
  });
  result.call("scrollToLocation", { sectionIndex: 1 });
  result.call("scrollToEnd");
  result.drain();
  expect(result.batches.at(-1)?.ops).toEqual([
    { op: "scroll_list", id: 65536, end: true },
  ]);
  result.call("scrollToLocation", { sectionIndex: 1 });
  result.show(undefined, {
    section: true,
    sections: [{ key: "a", data: ["a"] }],
  });
  result.drain();
  expect(result.batches.at(-1)?.ops.some((op) => op.op === "scroll_list")).toBe(
    false,
  );
  expect(result.errors).toHaveLength(1);
  result.save();
  result.unmount();
  result.drain();
  expect(() =>
    result.call("scrollToLocation", { sectionIndex: -1 }),
  ).not.toThrow();
});

test("hidden Activity sends the initial request in its creating batch", () => {
  const result = mounted({
    mode: "hidden",
    initialScrollIndex: 1,
    windowed: true,
  });
  expect(result.batches).toHaveLength(1);
  expect(result.batches[0]?.ops.at(-1)).toEqual({
    op: "scroll_list",
    id: 65536,
    index: 1,
    view_position: 0,
    view_offset: 0,
  });
});

test("SectionList waits for its first logical rows and mounts the target reservoir", () => {
  const result = mounted({
    section: true,
    sections: [],
    windowed: true,
    initialScrollIndex: 2,
  });
  expect(result.batches[0]?.ops.some((op) => op.op === "scroll_list")).toBe(
    false,
  );
  result.show(undefined, {
    section: true,
    windowed: true,
    initialScrollIndex: 2,
    initialNumToRender: 1,
  });
  result.drain();
  expect(result.batches[1]?.ops.at(-1)).toMatchObject({
    op: "scroll_list",
    index: 2,
  });
  expect(
    result.batches[1]?.ops.find((op) => op.op === "list_rows"),
  ).toMatchObject({
    mounted: [
      { start: 0, count: 1 },
      { start: 2, count: 1 },
    ],
  });
});

function thrown(action: () => void): unknown {
  try {
    action();
  } catch (error) {
    return error;
  }
  throw new Error("Expected action to throw");
}

test("initial and location validation use the specified error classes", () => {
  for (const [initialScrollIndex, name] of [
    [0.5, "TypeError"],
    [2, "RangeError"],
  ] as const) {
    const result = runtime();
    expect(
      thrown(() => {
        result.show(undefined, { initialScrollIndex });
        result.drain();
      }),
    ).toMatchObject({ name });
  }
  const result = mounted({ section: true });
  for (const [params, name] of [
    [{ sectionIndex: 0.5 }, "TypeError"],
    [{ sectionIndex: 1 }, "RangeError"],
    [{ sectionIndex: 0, itemIndex: 2 }, "RangeError"],
    [{ sectionIndex: 0, animated: true }, "TypeError"],
  ] as const)
    expect(thrown(() => result.call("scrollToLocation", params))).toMatchObject(
      { name },
    );
});
