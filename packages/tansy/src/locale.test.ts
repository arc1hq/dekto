import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host, ServiceHost } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type EnvironmentSnapshot,
  type Locale,
  PROTOCOL_VERSION,
} from "./protocol.js";

const compiled = await build({
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `
      import {createElement as h} from 'react';
      import {
        createRoot, getLocale, Text, useColorScheme, useLocale, useTitlebar,
        useWindowDimensions,
      } from './index.ts';
      const root = createRoot(0);
      const counts = {locale: 0, size: 0, scheme: 0, titlebar: 0};
      const seen = [];
      function LocaleProbe() {
        counts.locale++;
        const locale = useLocale();
        seen.push(locale);
        return h(Text, null, locale.months[0] + ' ' + locale.first_weekday);
      }
      function Size() {
        counts.size++;
        return h(Text, null, String(useWindowDimensions().width));
      }
      function Scheme() {
        counts.scheme++;
        return h(Text, null, String(useColorScheme()));
      }
      function Bar() {
        counts.titlebar++;
        return h(Text, null, String(useTitlebar().height));
      }
      globalThis.api = {
        show() {
          root.render([h(LocaleProbe, {key: 'l'}), h(Size, {key: 's'}),
            h(Scheme, {key: 'c'}), h(Bar, {key: 't'})]);
        },
        counts,
        last: () => seen[seen.length - 1],
        getLocale,
      };
    `,
  },
  bundle: true,
  write: false,
  format: "iife",
  platform: "neutral",
  define: { "process.env.NODE_ENV": '"production"' },
});
const code = compiled.outputFiles[0]?.text;
if (!code) throw new Error("Missing locale test bundle");

interface Api {
  show(): void;
  counts: { locale: number; size: number; scheme: number; titlebar: number };
  last(): Locale | undefined;
  getLocale(): Locale;
}

interface Sample {
  width?: number;
  color_scheme?: "light" | "dark";
  height?: number;
  locale?: Locale;
}

function runtime() {
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  const schedule = (callback: () => void) => {
    tasks.set(++nextTask, callback);
    return nextTask;
  };
  function snapshot(revision: number, sample: Sample): EnvironmentSnapshot {
    return Object.freeze({
      root: 0,
      revision,
      color_scheme: sample.color_scheme ?? "light",
      titlebar: {
        style: "standard" as const,
        height: sample.height ?? 0,
        leading: 0,
      },
      locale: sample.locale ?? enUSLocale,
      window: {
        width: sample.width ?? 800,
        height: 600,
        scale: 2,
        font_scale: 1 as const,
      },
    });
  }
  let cache = snapshot(0, {});
  let listener: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  const host: Host & Pick<ServiceHost, "getEnvironment" | "listenEnvironment"> =
    {
      startup: { version: PROTOCOL_VERSION, roots: [0], environment: cache },
      acknowledge() {},
      caught() {},
      commit() {},
      listen() {},
      getEnvironment: () => cache,
      listenEnvironment(callback) {
        listener = callback;
      },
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
    let iterations = 0;
    while (tasks.size) {
      if (++iterations > 100_000) throw new Error("Unsettled scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  let revision = 0;
  let values: Sample = {};
  return {
    ...context.api,
    drain,
    publish(change: Sample) {
      values = { ...values, ...change };
      cache = snapshot(++revision, values);
      listener?.(cache);
      drain();
    },
  };
}

/** A frozen deep copy, as each native delivery is a new frozen object. */
function delivered(locale: Locale, edit: Partial<Locale> = {}): Locale {
  const copy = structuredClone({ ...locale, ...edit });
  for (const value of Object.values(copy))
    if (Array.isArray(value)) Object.freeze(value);
  return Object.freeze(copy);
}

test("useLocale rerenders only on a locale change and keeps identity otherwise", () => {
  const app = runtime();
  app.show();
  app.drain();
  const first = app.last();
  expect(first).toBe(enUSLocale);
  expect(app.getLocale()).toBe(first);
  const counts = { ...app.counts };
  app.publish({ width: 900 });
  app.publish({ color_scheme: "dark" });
  app.publish({ height: 38 });
  expect(app.counts.locale).toBe(counts.locale);
  expect(app.counts.size).toBe(counts.size + 1);
  expect(app.counts.scheme).toBe(counts.scheme + 1);
  expect(app.counts.titlebar).toBe(counts.titlebar + 1);
  // An equal locale in a new delivery (a time-zone republish) keeps identity.
  app.publish({ locale: delivered(enUSLocale) });
  expect(app.counts.locale).toBe(counts.locale);
  expect(app.getLocale()).toBe(first);
  // Any changed value, even one array entry, is a new locale.
  const months = [...enUSLocale.months];
  months[0] = "Januar";
  const german = delivered(enUSLocale, { months, first_weekday: 2 });
  app.publish({ locale: german });
  expect(app.counts.locale).toBe(counts.locale + 1);
  expect(app.last()).toBe(german);
  expect(app.getLocale()).toBe(german);
  const others = { ...app.counts };
  app.publish({ locale: delivered(german) });
  expect(app.counts).toEqual(others);
  expect(app.getLocale()).toBe(german);
});

test("locale hooks add at most 250 B gzip and nothing when unused", async () => {
  async function bundle(contents: string, strip: boolean) {
    const result = await build({
      stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      minify: true,
      metafile: true,
      define: hostDefines(true),
      plugins: [
        ...hostPlugins(),
        {
          name: "omit-locale",
          setup(builder) {
            // DateCalendar, and DatePicker through its overlay, read the locale;
            // omit them on each side so `added` measures the hooks alone.
            builder.onLoad({ filter: /[/\\]index\.ts$/ }, (args) => {
              const text = readFileSync(args.path, "utf8").replace(
                /export \{[^}]*\} from "\.\/(date-calendar|date-picker)\.js";\n/g,
                "",
              );
              return {
                contents: strip
                  ? text.replace(
                      /export \{ getLocale, useLocale \} from "\.\/locale\.js";\n/g,
                      "",
                    )
                  : text,
                loader: "ts",
              };
            });
          },
        },
      ],
    });
    const output = result.outputFiles[0]?.text;
    if (!output) throw new Error("Missing bundle");
    expect(
      Object.keys(result.metafile.inputs).filter(
        (path) =>
          path.includes("node_modules/") &&
          !/node_modules\/(react|react-reconciler|scheduler)\//.test(path),
      ),
    ).toEqual([]);
    expect(
      Object.keys(result.metafile.inputs).filter((path) =>
        path.endsWith("validate-locale.ts"),
      ),
    ).toEqual([]);
    return output;
  }
  const gzip = (text: string) => gzipSync(text, { level: 9 }).length;
  const full = await bundle("export * from './index.ts'", false);
  const baseline = await bundle("export * from './index.ts'", true);
  expect(full).toContain("weekdays_very_short");
  expect(baseline).not.toContain("weekdays_very_short");
  const added = gzip(full) - gzip(baseline);
  const unused = "export {View, render} from './index.ts'";
  const unusedFull = await bundle(unused, false);
  const unusedBaseline = await bundle(unused, true);
  console.log(
    `Locale gzip level 9: full=${gzip(full)}, without=${gzip(baseline)}, added=${added}; unused raw delta=${unusedFull.length - unusedBaseline.length}, gzip delta=${gzip(unusedFull) - gzip(unusedBaseline)}`,
  );
  expect(added).toBeLessThanOrEqual(250);
  expect(unusedFull).not.toContain("weekdays_very_short");
  expect(unusedFull).not.toContain("Locale listener failed");
});
