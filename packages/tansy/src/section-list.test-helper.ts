import { readFileSync, writeFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect } from "vitest";
import type { Host } from "./host.js";
import {
  type Batch,
  type ListRowMetadata,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import type { Section } from "./section-list.js";
import { enUSLocale } from "./locale.test-helper.js";

const compiled = await build({
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `
      import {createElement as h} from 'react';
      import {createRoot, List, SectionList, Text} from './index.ts';
      import {IndexedList} from './list.ts';
      import {arrayRowSource} from './list-diff.ts';
      const root = createRoot(0);
      const keyExtractor = item => item;
      const renderItem = ({item, index, section}) => h(Text, null, section.key + ':' + index + ':' + item);
      const renderSectionHeader = ({section}) => h(Text, null, 'H:' + section.key);
      const renderSectionFooter = ({section}) => h(Text, null, 'F:' + section.key);
      const ItemSeparatorComponent = ({leadingItem, trailingItem}) => h(Text, null, leadingItem + '/' + trailingItem);
      const SectionSeparatorComponent = ({section, edge}) => h(Text, null, section.key + '/' + edge);
      const nullHeader = () => null;
      const overrideRender = ({item, index, section}) => h(Text, null, 'override:' + section.key + ':' + index + ':' + item);
      const overrideKey = (item, index) => 'override:' + index;
      const overrideSeparator = ({section, leadingItem, trailingItem}) => h(Text, null, 'override-separator:' + section.key + ':' + leadingItem + ':' + trailingItem);
      const accessibility = ({item, index, section}) => ({accessibilityLabel: 'accessible:' + section.key + ':' + index + ':' + item});
      const renderRow = ({item}) => h(Text, null, item);
      globalThis.api = {
        show(sections, options = {}) {
          if (options.overrides) sections = sections.map((section, index) => index === 0
            ? {...section, renderItem: overrideRender, keyExtractor: overrideKey, ItemSeparatorComponent: overrideSeparator} : section);
          root.render(h(SectionList, {sections, keyExtractor, renderItem, getItemAccessibility: accessibility,
            renderSectionHeader: options.nullHeader ? nullHeader : renderSectionHeader,
            renderSectionFooter, ItemSeparatorComponent, SectionSeparatorComponent,
            initialNumToRender: 3, ...options}));
        },
        list(data, options = {}) {
          root.render(h(List, {data, keyExtractor, renderItem: renderRow, initialNumToRender: 3, ...options}));
        },
        indexed(data, rowMetadata, options = {}) {
          root.render(h(IndexedList, {source: arrayRowSource(data, keyExtractor), rowMetadata,
            renderItem: renderRow, initialNumToRender: 3, ...options}));
        },
      };
    `,
  },
  bundle: true,
  write: false,
  format: "iife",
  platform: "node",
  define: { "process.env.NODE_ENV": '"production"' },
});
const code = compiled.outputFiles[0]?.text;
if (!code) throw new Error("Missing SectionList test bundle");

interface Api {
  show(sections: readonly Section<string>[], options: object): void;
  list(data: readonly string[], options: object): void;
  indexed(
    data: readonly string[],
    rowMetadata: readonly ListRowMetadata[],
    options: object,
  ): void;
}

/**
 * A production-mode bundle on a fake host. Each method without `post` drains the
 * scheduler; `post` and `render` leave work queued so that a range answer and an
 * edit can land in one React commit.
 */
export function runtime() {
  const batches: Batch[] = [];
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let revision = 0;
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard", height: 0, leading: 0 },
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
      for (const op of batch.ops)
        if (op.op === "list_rows") revision = op.revision;
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  const schedule = (callback: () => void) => {
    tasks.set(++nextTask, callback);
    return nextTask;
  };
  const context = runInNewContext(`${code}; globalThis`, {
    __tansy: host,
    console,
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  }) as { api: Api };
  function drain() {
    let count = 0;
    while (tasks.size) {
      if (++count > 1000) throw new Error("Unsettled SectionList scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  /** Posts a request naming the last committed rows revision, or an explicit one. */
  function post(
    start: number,
    end: number,
    focus: number | null = null,
    requestRevision = revision,
  ) {
    receivers?.event({
      node: 65536,
      kind: "list_range",
      priority: "continuous",
      revision: requestRevision,
      start,
      end,
      drag: null,
      focus,
    });
  }
  return {
    batches,
    drain,
    post,
    get revision() {
      return revision;
    },
    render(sections: readonly Section<string>[], options: object) {
      context.api.show(sections, options);
    },
    show(sections: readonly Section<string>[], options: object) {
      context.api.show(sections, options);
      drain();
    },
    list(data: readonly string[], options: object) {
      context.api.list(data, options);
      drain();
    },
    indexed(
      data: readonly string[],
      rowMetadata: readonly ListRowMetadata[],
      options: object,
    ) {
      context.api.indexed(data, rowMetadata, options);
      drain();
    },
    request(start: number, end: number, focus: number | null = null) {
      post(start, end, focus);
      drain();
    },
  };
}

/** The mounted runs of the last batch's `list_rows`, if it has one. */
export function mountedRuns(batch: Batch | undefined) {
  const rows = batch?.ops.find((op) => op.op === "list_rows");
  return rows?.op === "list_rows" ? rows.mounted : undefined;
}

/** Compares batches with a reconciler golden, rewriting it on request. */
export function expectGolden(name: string, batches: readonly Batch[]): void {
  const golden = { scenario: name, roots: [0], batches };
  const path = new URL(
    `../../../fixtures/reconciler/${name}.json`,
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
}
