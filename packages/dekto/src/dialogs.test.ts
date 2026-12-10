import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type { Dialogs } from "./dialogs.js";
import type { DialogMember, HostApiErrorCode } from "./host.js";
import { compile, createRealm } from "./realm.test-helper.js";

const code = await compile(`
  import { createElement as h, useEffect, useLayoutEffect, useState } from "react";
  import { createRoot, Dialogs, useDialogs, Window } from "./src/index.ts";
  // Every Dialogs object each named probe rendered with, in order.
  const seen = {};
  // What a probe's dialog call during its first render resolved or rejected with.
  const early = {};
  // What a probe's dialog call from its first layout or passive effect settled as.
  const effects = {};
  const settled = (promise) =>
    promise.then((value) => ({ value }), (error) => ({ error }));
  // Each probe's own rerender, so a probe inside a Window renders again too.
  const rerenders = [];
  function Probe({ name, call, effect }) {
    const [, setRound] = useState(0);
    rerenders.push(() => setRound((round) => round + 1));
    const dialogs = useDialogs();
    const renders = (seen[name] ??= []);
    if (call && renders.length === 0)
      early[name] = dialogs.open().then(
        (value) => ({ value }),
        (error) => ({ error }),
      );
    renders.push(dialogs);
    useLayoutEffect(() => {
      if (effect === "layout") effects[name] = settled(dialogs.open({ message: name }));
    }, []);
    useEffect(() => {
      if (effect === "passive") effects[name] = settled(dialogs.save({ message: name }));
    }, []);
    return null;
  }
  function App({ windows, effects }) {
    return [
      h(Probe, { key: "main", name: "main" }),
      ...windows.map((key) =>
        h(
          Window,
          { key, title: key, width: 320, height: 240 },
          effects
            ? [
                h(Probe, { key: 1, name: key + "1", effect: "layout" }),
                h(Probe, { key: 2, name: key + "2", effect: "passive" }),
              ]
            : [
                h(Probe, { key: 1, name: key + "1", call: true }),
                h(Probe, { key: 2, name: key + "2" }),
              ],
        ),
      ),
    ];
  }
  let root;
  globalThis.api = {
    Dialogs,
    seen,
    early,
    effects,
    mount(windows = [], effects = false) {
      root ??= createRoot(0);
      root.render(h(App, { windows, effects }));
    },
    rerender() { for (const rerender of rerenders.splice(0)) rerender(); },
  };
`);

/** How a call the bundle made itself settled. */
interface Settled {
  readonly value?: unknown;
  readonly error?: unknown;
}

interface Api {
  readonly Dialogs: Dialogs;
  readonly seen: Readonly<Record<string, readonly Dialogs[]>>;
  readonly early: Readonly<Record<string, Promise<Settled>>>;
  readonly effects: Readonly<Record<string, Promise<Settled>>>;
  mount(windows?: readonly string[], effects?: boolean): void;
  rerender(): void;
}

/** A request the fake member received, as the facade built it. */
type Request = Parameters<DialogMember>[0];

/** An Error carrying a host code, as native constructs one. */
function coded(errorCode: HostApiErrorCode): Error {
  return Object.assign(new Error(`dialog: ${errorCode}`), { code: errorCode });
}

interface RuntimeOptions {
  /** Whether the host has the member (a runner before host interface 9 lacks it). */
  readonly member?: boolean;
  /**
   * What the member does with a request: return a value or a Promise, or throw, as
   * native admission does synchronously. Resolves null (a cancel) when absent.
   */
  readonly answer?: (request: Request) => unknown;
  /** The startup roots; the main window's alone by default. */
  readonly roots?: number[];
}

/** A bundle whose host serves the dialog member through `answer`. */
function runtime(options: RuntimeOptions = {}) {
  const requests: Request[] = [];
  // One implementation serves both overloads of the member's call signature.
  const dialog = ((request: Request) => {
    requests.push(request);
    const answer = options.answer ? options.answer(request) : null;
    return answer instanceof Promise ? answer : Promise.resolve(answer);
  }) as DialogMember;
  const realm = createRealm(code, {
    settle: true,
    // A <Window> follows its environment.
    environmentService: true,
    ...(options.roots === undefined ? {} : { roots: options.roots }),
    services: () => (options.member === false ? {} : { dialog }),
  });
  return { api: realm.globals.api as Api, realm, requests };
}

/** The open request native gets for `Dialogs.open()` on the main window. */
const OPEN_DEFAULTS = {
  root: 0,
  op: "open",
  files: true,
  folders: false,
  multiple: false,
  types: [],
  writable: false,
};

const invalidArgument = (message: string) =>
  expect.objectContaining({
    name: "TypeError",
    code: "invalid_argument",
    message,
  });

test("open without options sends every flag with its default and resolves native's picks", async () => {
  const picks = [{ handle: 3, name: "a.txt", kind: "file", path: null }];
  const { api, requests } = runtime({ answer: () => picks });
  await expect(api.Dialogs.open()).resolves.toBe(picks);
  expect(requests).toEqual([OPEN_DEFAULTS]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual([
    "root",
    "op",
    "files",
    "folders",
    "multiple",
    "types",
    "writable",
  ]);
});

test("open sends each given option, and a cancel resolves null", async () => {
  const { api, requests } = runtime();
  const options = {
    files: false,
    folders: true,
    multiple: true,
    types: ["png", "jpg"],
    message: "Pick a folder",
    buttonLabel: "Import",
    writable: true,
  };
  await expect(api.Dialogs.open(options)).resolves.toBeNull();
  expect(requests).toEqual([{ root: 0, op: "open", ...options }]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual([
    "root",
    "op",
    "files",
    "folders",
    "multiple",
    "types",
    "message",
    "buttonLabel",
    "writable",
  ]);
});

test("save without options sends only its op and an empty types list", async () => {
  const target = { handle: 4, name: "Untitled.txt", path: null };
  const { api, requests } = runtime({ answer: () => target });
  await expect(api.Dialogs.save()).resolves.toBe(target);
  expect(requests).toEqual([{ root: 0, op: "save", types: [] }]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual(["root", "op", "types"]);
});

test("save sends each given option", async () => {
  const { api, requests } = runtime();
  const options = {
    defaultName: "Untitled.txt",
    types: ["txt"],
    message: "Save the note",
    buttonLabel: "Export",
  };
  await expect(api.Dialogs.save(options)).resolves.toBeNull();
  expect(requests).toEqual([{ root: 0, op: "save", ...options }]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual([
    "root",
    "op",
    "defaultName",
    "types",
    "message",
    "buttonLabel",
  ]);
});

test("each option is read once", async () => {
  const { api, requests } = runtime();
  let reads = 0;
  const options = {
    get types() {
      reads++;
      return ["md"];
    },
  };
  await api.Dialogs.open(options);
  await api.Dialogs.save(options);
  expect(reads).toBe(2);
  expect(requests.map((request) => request.types)).toEqual([["md"], ["md"]]);
});

test.each([
  ["open", "writeable", "Dialogs.open: unsupported option writeable"],
  ["open", "defaultName", "Dialogs.open: unsupported option defaultName"],
  ["save", "multiple", "Dialogs.save: unsupported option multiple"],
] as const)(
  "%s rejects the option %s before sending anything",
  async (method, key, message) => {
    const { api, requests } = runtime();
    await expect(api.Dialogs[method]({ [key]: true })).rejects.toEqual(
      invalidArgument(message),
    );
    expect(requests).toEqual([]);
  },
);

test("a symbol or non-enumerable option key is refused as any other", async () => {
  const { api, requests } = runtime();
  await expect(
    api.Dialogs.open({ [Symbol("writable")]: true }),
  ).rejects.toEqual(
    invalidArgument("Dialogs.open: unsupported option Symbol(writable)"),
  );
  await expect(
    api.Dialogs.save(
      Object.defineProperty({}, "hidden", { value: true, enumerable: false }),
    ),
  ).rejects.toEqual(invalidArgument("Dialogs.save: unsupported option hidden"));
  expect(requests).toEqual([]);
});

test.each([null, "png"])(
  "open and save reject the options %j before sending anything",
  async (options) => {
    const { api, requests } = runtime();
    // @ts-expect-error: the options must be an object.
    await expect(api.Dialogs.open(options)).rejects.toEqual(
      invalidArgument("Dialogs.open: options must be an object"),
    );
    // @ts-expect-error: the options must be an object.
    await expect(api.Dialogs.save(options)).rejects.toEqual(
      invalidArgument("Dialogs.save: options must be an object"),
    );
    expect(requests).toEqual([]);
  },
);

test("a type written with its dot is refused with the fix, before sending anything", async () => {
  const { api, requests } = runtime();
  await expect(api.Dialogs.open({ types: ["txt", ".png"] })).rejects.toEqual(
    invalidArgument('Dialogs.open: write "png", not ".png"'),
  );
  await expect(api.Dialogs.save({ types: [".txt"] })).rejects.toEqual(
    invalidArgument('Dialogs.save: write "txt", not ".txt"'),
  );
  expect(requests).toEqual([]);
});

test("types that are not a list of strings reach native as given, for native to refuse", async () => {
  const { api, requests } = runtime();
  // Neither is a dotted extension the facade can name a fix for.
  // @ts-expect-error: types is a list, not a string.
  await expect(api.Dialogs.open({ types: ".png" })).resolves.toBeNull();
  // @ts-expect-error: each type is a string.
  await expect(api.Dialogs.open({ types: [5] })).resolves.toBeNull();
  expect(requests.map((request) => request.types)).toEqual([".png", [5]]);
});

test("with no startup root the main window's dialogs reject invalid_root", async () => {
  const { api, requests } = runtime({ roots: [] });
  await expect(api.Dialogs.save()).rejects.toEqual(
    expect.objectContaining({ code: "invalid_root" }),
  );
  expect(requests).toEqual([]);
});

test("without the host member open and save reject unavailable", async () => {
  const { api } = runtime({ member: false });
  const unavailable = expect.objectContaining({
    name: "Error",
    code: "unavailable",
    message: "Dialogs: this runner has no file dialogs",
  });
  await expect(api.Dialogs.open()).rejects.toEqual(unavailable);
  await expect(api.Dialogs.save()).rejects.toEqual(unavailable);
});

test.each(["busy", "not_ready", "invalid_argument", "too_large"] as const)(
  "a synchronous host throw of %s rejects open and save with the host's own error",
  async (errorCode) => {
    const error = coded(errorCode);
    const { api, requests } = runtime({
      answer: () => {
        throw error;
      },
    });
    // A throw from the call itself would fail here, before expect sees a Promise.
    const open = api.Dialogs.open();
    const save = api.Dialogs.save();
    await expect(open).rejects.toBe(error);
    await expect(save).rejects.toBe(error);
    expect(requests).toHaveLength(2);
  },
);

test("a host rejection reaches the caller as it is", async () => {
  const error = coded("window_closed");
  const { api } = runtime({ answer: () => Promise.reject(error) });
  await expect(api.Dialogs.open()).rejects.toBe(error);
});

test("useDialogs outside any Window is the main window's Dialogs", async () => {
  const { api, realm, requests } = runtime();
  api.mount();
  realm.drain();
  const main = api.seen.main?.[0];
  expect(main).toBe(api.Dialogs);
  await main?.save();
  expect(requests).toEqual([{ root: 0, op: "save", types: [] }]);
});

test("useDialogs in a Window sheets on that window's root, with one object per window", async () => {
  const { api, realm, requests } = runtime();
  api.mount(["a", "b"]);
  realm.drain();
  const opened = realm.batches
    .flatMap((batch) => batch.ops)
    .flatMap((op) => (op.op === "open_window" ? [op.root] : []));
  expect(opened).toHaveLength(2);
  api.rerender();
  realm.drain();
  // Each probe rendered twice: the mount and the rerender.
  expect(
    Object.fromEntries(
      Object.entries(api.seen).map(([name, renders]) => [name, renders.length]),
    ),
  ).toEqual({ main: 2, a1: 2, a2: 2, b1: 2, b2: 2 });
  const [a1, a2, b1] = ["a1", "a2", "b1"].map((name) => api.seen[name] ?? []);
  const a = a1?.[0];
  for (const dialogs of [...(a1 ?? []), ...(a2 ?? [])]) expect(dialogs).toBe(a);
  const b = b1?.[0];
  expect(b).not.toBe(a);
  expect(b).not.toBe(api.Dialogs);
  expect(realm.uncaught).toEqual([]);
  await a?.open();
  await b?.save();
  expect(requests).toEqual([
    { ...OPEN_DEFAULTS, root: opened[0] },
    { root: opened[1], op: "save", types: [] },
  ]);
});

test("a Window's dialogs called before its opening commit reject invalid_root", async () => {
  const { api, realm, requests } = runtime();
  api.mount(["a"]);
  realm.drain();
  await expect(api.early.a1).resolves.toEqual({
    error: expect.objectContaining({
      name: "Error",
      code: "invalid_root",
      message: "Dialogs: the window is not open yet; call from an event",
    }),
  });
  expect(requests).toEqual([]);
});

test("a Window's dialogs called from its content's first layout and passive effects sheet on it", async () => {
  const { api, realm, requests } = runtime();
  api.mount(["e"], true);
  realm.drain();
  const opened = realm.batches
    .flatMap((batch) => batch.ops)
    .flatMap((op) => (op.op === "open_window" ? [op.root] : []));
  expect(opened).toHaveLength(1);
  await expect(api.effects.e1).resolves.toEqual({ value: null });
  await expect(api.effects.e2).resolves.toEqual({ value: null });
  expect(requests).toEqual([
    { ...OPEN_DEFAULTS, root: opened[0], message: "e1" },
    { root: opened[0], op: "save", types: [], message: "e2" },
  ]);
});

test("the Dialogs facade stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    `${fixed}\nexport { Dialogs, useDialogs } from './dialogs.ts';`,
    { hostPlugins: false },
  );
  expect(baseline.code).not.toContain("buttonLabel");
  expectWithinBudget(
    "dialogsFacade",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["dialogs.ts"], "buttonLabel");
});
