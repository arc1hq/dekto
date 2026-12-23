import {
  opsOf,
  textAfter,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type {
  AlertRequest,
  AlertResult,
} from "../../../packages/dekto/src/host.js";
import type {
  Batch,
  Kind,
  MenuItem,
  Op,
} from "../../../packages/dekto/src/protocol.js";
import {
  type QuitAnswer,
  quitHost,
} from "../../../packages/dekto/src/quit-request.test-helper.js";
import {
  compile,
  createRealm,
  type Realm,
} from "../../../packages/dekto/src/realm.test-helper.js";
import { storageOver } from "../../../packages/dekto/src/storage.test-helper.js";
import {
  settleGallery,
  typed,
} from "../../../testbench/src/gallery.test-helper.js";

/**
 * The chat app in a realm, with the parts of the host it uses faked: storage, alerts, the
 * quit question and `fetch`. Dev-only: `index.tsx` never imports this file.
 */

/**
 * The production app, except that each element whose only child is a string records that
 * string in the global `rendered` when it is made, so a test sees what React rendered.
 */
const script = await compile('import "../../examples/chat/src/index.tsx";', {
  production: true,
  plugins: [
    {
      name: "record-rendered-text",
      setup(build) {
        build.onResolve({ filter: /^react\/jsx-runtime$/ }, (args) =>
          args.importer.includes("/examples/chat/") &&
          args.namespace !== "recorded"
            ? { path: args.path, namespace: "recorded", pluginData: args }
            : undefined,
        );
        build.onLoad({ filter: /.*/, namespace: "recorded" }, (args) => ({
          resolveDir: args.pluginData.resolveDir,
          contents: `
            import * as runtime from "react/jsx-runtime";
            export const Fragment = runtime.Fragment;
            const recorded = (make) => (type, props, key) => {
              if (typeof props.children === "string")
                globalThis.rendered.push(props.children);
              return make(type, props, key);
            };
            export const jsx = recorded(runtime.jsx);
            export const jsxs = recorded(runtime.jsxs);`,
        }));
      },
    },
  ],
});

/** What is on screen after every batch of `batches`, by node. */
function pageOf(batches: readonly Batch[]) {
  const kinds = new Map<number, Kind>();
  const children = new Map<number, number[]>();
  for (const op of batches.flatMap((batch) => batch.ops)) {
    if (op.op === "create") kinds.set(op.id, structuredClone(op.kind));
    else if (op.op === "text" || op.op === "append_text")
      kinds.set(op.id, { raw: textAfter(op, kinds.get(op.id)?.raw) });
    else if (op.op === "patch") {
      const props = Object.values(kinds.get(op.id) ?? {})[0];
      for (const [key, change] of Object.entries(op.props)) {
        if (change === "reset") Reflect.deleteProperty(props, key);
        else if (typeof change === "object" && change !== null)
          Reflect.set(props, key, Reflect.get(change, "set"));
        else if (change !== "keep") Reflect.set(props, key, change);
      }
    } else if (op.op === "append" || op.op === "insert") {
      const siblings = children.get(op.parent) ?? [];
      const before = op.op === "insert" ? siblings.indexOf(op.before) : -1;
      siblings.splice(before < 0 ? siblings.length : before, 0, op.child);
      children.set(op.parent, siblings);
    } else if (op.op === "remove") {
      const siblings = children.get(op.parent) ?? [];
      siblings.splice(siblings.indexOf(op.child), 1);
    }
  }
  const under = (id: number): number[] => [
    id,
    ...(children.get(id) ?? []).flatMap(under),
  ];
  return {
    kinds,
    under,
    children: (id: number) => children.get(id) ?? [],
    /** Every node on screen, from the top. */
    nodes: under(0),
    textsUnder: (id: number) =>
      under(id).flatMap((node) => kinds.get(node)?.raw ?? []),
  };
}

const labelOf = (kind: Kind | undefined) =>
  (kind?.view ?? kind?.text_input ?? kind?.activity_indicator)?.accessibility
    ?.label;

/** One request the app made, which the test answers. */
export interface HeldRequest {
  readonly url: string;
  readonly headers: Headers;
  /** The parsed JSON body. */
  readonly body: unknown;
  readonly signal: AbortSignal;
  /** Answers with the head of a stream, and gives what writes the stream. */
  stream(): ScriptedReply;
  respond(response: Response): void;
  fail(error: unknown): void;
}

/** What Dekto's `fetch` fails with when there is no connection, or no longer one. */
export const refusedConnection = () =>
  Object.assign(new TypeError("Network request failed: no connection"), {
    code: "connect",
  });

/** Writes a reply's events as the Messages API does. */
export interface ScriptedReply {
  /** One event of this type; `fields` are the rest of its JSON. */
  event(type: string, fields?: object): void;
  /** One piece of the reply's text. */
  piece(text: string): void;
  /** The events that end a complete reply. */
  finish(stopReason?: string): void;
  /** Ends the body, as a server that goes away does. */
  close(): void;
  /** Breaks the connection, which fails the body as Dekto's `fetch` does. */
  break(): void;
}

function held(
  input: string | URL | Request,
  init: RequestInit | undefined,
  resolve: (response: Response) => void,
  reject: (error: unknown) => void,
): HeldRequest {
  const signal = init?.signal;
  if (!signal) throw new Error("The app sent a request it cannot stop");
  signal.addEventListener("abort", () => reject(signal.reason));
  return {
    url: String(input),
    headers: new Headers(init.headers),
    body: JSON.parse(String(init.body)),
    signal,
    respond: resolve,
    fail: reject,
    stream() {
      const { readable, writable } = new TransformStream<
        Uint8Array,
        Uint8Array
      >();
      const body = writable.getWriter();
      // The app reads the failures; the writer's own promises would be uncaught.
      body.closed.catch(() => {});
      const ignore = () => {};
      signal.addEventListener("abort", () => {
        body.abort(signal.reason).catch(ignore);
      });
      const event = (type: string, fields: object = {}) => {
        const data = JSON.stringify({ type, ...fields });
        body
          .write(new TextEncoder().encode(`event: ${type}\ndata: ${data}\n\n`))
          .catch(ignore);
      };
      resolve(new Response(readable));
      return {
        event,
        piece: (text) =>
          event("content_block_delta", {
            index: 0,
            delta: { type: "text_delta", text },
          }),
        finish(stopReason = "end_turn") {
          event("message_delta", { delta: { stop_reason: stopReason } });
          event("message_stop");
        },
        close: () => void body.close().catch(ignore),
        break: () => void body.abort(refusedConnection()).catch(ignore),
      };
    },
  };
}

/** What a launch may start from. */
export interface LaunchOptions {
  /** What storage holds; the app writes to it. */
  readonly store?: Map<string, string>;
  /** Whether storage reaches the disk; true unless another copy of the app has it. */
  readonly persistent?: boolean;
}

/** Starts the app and waits until it is idle, as after every step below. */
export async function launch(options: LaunchOptions = {}) {
  const { store = new Map<string, string>(), persistent = true } = options;
  const requests: HeldRequest[] = [];
  const alerts: {
    readonly request: AlertRequest;
    readonly answer: (result: AlertResult) => void;
  }[] = [];
  const quit = quitHost();
  let refusal: Error | undefined;
  let ids = 0;
  const rendered: string[] = [];
  const realm: Realm = createRealm(script, {
    environmentService: true,
    settle: true,
    globals: {
      rendered,
      AbortController,
      TextDecoder,
      URL,
      crypto: { randomUUID: () => `id-${ids++}` },
      fetch: (input: string | URL | Request, init?: RequestInit) =>
        new Promise<Response>((resolve, reject) => {
          requests.push(held(input, init, resolve, reject));
        }),
    },
    services: (records) => ({
      ...quit.services(records),
      storage: storageOver(store, { persistent, refuse: () => refusal }),
      alert: (request) =>
        new Promise((answer) => {
          alerts.push({ request, answer });
        }),
    }),
  });
  let revision = 0;
  let acknowledged = 0;

  /** Runs what is due, and answers each text the app gave a field as native does. */
  async function settle() {
    for (;;) {
      await settleGallery(realm);
      const batch = realm.batches[acknowledged];
      if (!batch) return;
      acknowledged++;
      for (const op of opsOf(batch, "set_input_state"))
        if (op.text !== undefined)
          realm.event(
            Object.assign(typed(op.id, op.text, ++revision), { sync: true }),
          );
    }
  }
  const page = () => pageOf(realm.batches);

  /** The node on screen with this accessibility label. */
  function labelled(label: string): number {
    const { nodes, kinds } = page();
    const found = nodes.filter((id) => labelOf(kinds.get(id)) === label).at(-1);
    if (found === undefined) throw new Error(`Nothing is labelled "${label}"`);
    return found;
  }

  /** The item of the menu bar with this label. */
  function menuItem(label: string) {
    const bar = realm.batches
      .flatMap((batch) => opsOf(batch, "menu_bar"))
      .at(-1)?.menu;
    const items: MenuItem[] = [
      ...(bar?.app_items ?? []),
      ...(bar?.menus ?? []).flatMap((menu) =>
        "items" in menu ? menu.items : [],
      ),
    ];
    for (const item of items)
      if ("item" in item && item.label === label) return item;
    throw new Error(`The menu bar has no "${label}"`);
  }

  /** The conversations in the sidebar, from the top. */
  const titles = () => page().textsUnder(labelled("Conversations"));

  await settle();
  return {
    realm,
    store,
    requests,
    alerts,
    quit,
    rendered,
    settle,
    page,
    labelled,
    menuItem,
    /** Makes storage refuse every change with `error`, or take them again. */
    refuseStorage(error: Error | undefined) {
      refusal = error;
    },
    has: (label: string) => {
      const { nodes, kinds } = page();
      return nodes.some((id) => labelOf(kinds.get(id)) === label);
    },
    /** The face the button with this label draws in the key window. */
    face: (label: string) =>
      page().kinds.get(labelled(label))?.view?.style?.background,
    /** The colours drawn right behind what has this label. */
    behind(label: string) {
      const { nodes, kinds, children } = page();
      const node = labelled(label);
      const parent = nodes.find((id) => children(id).includes(node));
      return kinds.get(parent ?? -1)?.view?.style;
    },
    /** The newest request; throws when the app made none. */
    request(): HeldRequest {
      const request = requests.at(-1);
      if (!request) throw new Error("The app made no request");
      return request;
    },
    /** Every text in the part of the window with this label. */
    texts: (label: string) => page().textsUnder(labelled(label)),
    /** Replaces what a field holds, as typing or pasting does. */
    async type(field: string, text: string) {
      realm.event(typed(labelled(field), text, ++revision));
      await settle();
    },
    /**
     * Presses Enter in a field, as native answers it: the field submits, or the default
     * button is pressed. Throws when neither is declared, and while that button is disabled.
     */
    async enter(field: string) {
      const { nodes, kinds } = page();
      const input = labelled(field);
      const submits = kinds.get(input)?.text_input?.submit === true;
      // The last one is in the sheet on top: one that fades out is still mounted.
      const button = nodes
        .filter((id) => kinds.get(id)?.view?.default_action === true)
        .at(-1);
      const node = submits ? input : button;
      if (node === undefined || !(submits || kinds.get(node)?.view?.press))
        throw new Error(`Enter does nothing in ${field}`);
      const kind = submits ? "submit" : "press";
      realm.event({ node, kind, priority: "discrete" });
      await settle();
    },
    /** Presses what has this label, or says this and nothing else. */
    async press(label: string) {
      const { nodes, kinds, textsUnder } = page();
      const node = nodes.find((id) => {
        const kind = kinds.get(id);
        if (kind?.view?.press !== true) return false;
        return labelOf(kind) === label || textsUnder(id).join() === label;
      });
      if (node === undefined) throw new Error(`"${label}" cannot be pressed`);
      realm.event({ node, kind: "press", priority: "discrete" });
      await settle();
    },
    /** Every op the app sends while `action` runs. */
    async during(action: () => Promise<unknown>): Promise<Op[]> {
      const before = realm.batches.length;
      await action();
      return realm.batches.slice(before).flatMap(({ ops }) => ops);
    },
    /** Picks an item of the menu bar, as its shortcut does. */
    async choose(label: string) {
      const { item, disabled } = menuItem(label);
      if (disabled) throw new Error(`"${label}" is disabled`);
      realm.event({ node: 0, kind: "menu_select", item, priority: "discrete" });
      await settle();
    },
    /** Presses the button of the newest alert that says `text`. */
    async answerAlert(text: string) {
      const alert = alerts.at(-1);
      const index =
        alert?.request.buttons.findIndex((button) => button.text === text) ??
        -1;
      if (index < 0) throw new Error(`No alert offers "${text}"`);
      alert?.answer({ kind: "button", index });
      await settle();
    },
    /** Native has faded a closed sheet out. */
    async dismissed(label: string) {
      const node = labelled(label);
      realm.event({ node, kind: "dismiss", priority: "discrete" });
      await settle();
    },
    /** Asks as native does when the person quits; `answer` fills once the app decided. */
    async askToQuit() {
      const question: { answer?: QuitAnswer } = {};
      void quit.ask().then((answer) => {
        question.answer = answer;
      });
      await settle();
      return question;
    },
    /** The label of what the app last asked native to focus. */
    focused: () => {
      const focus = realm.batches
        .flatMap((batch) => opsOf(batch, "focus"))
        .at(-1);
      return focus && labelOf(page().kinds.get(focus.id));
    },
    titles,
    /** Clicks a conversation in the sidebar. */
    async click(title: string) {
      const index = titles().indexOf(title);
      const node = labelled("Conversations");
      const rows = realm.batches
        .flatMap((batch) => opsOf(batch, "list_rows"))
        .filter(({ id }) => id === node)
        .at(-1);
      realm.event({
        node,
        kind: "selection_change",
        priority: "discrete",
        // Above every revision the app's own selections took.
        revision: 1_000 + ++revision,
        rows_revision: rows?.revision ?? 0,
        ranges: [{ start: index, count: 1 }],
        anchor: index,
        cursor: index,
        sync: false,
      });
      await settle();
    },
    async doubleClick(title: string) {
      const index = titles().indexOf(title);
      realm.event({
        node: labelled("Conversations"),
        kind: "row_action",
        row: page().children(labelled("Conversations"))[index] ?? -1,
        index,
        priority: "discrete",
      });
      await settle();
    },
    async rightClick(title: string) {
      const { kinds, under } = page();
      const row = under(labelled("Conversations")).find(
        (id) =>
          kinds.get(id)?.view?.context_menu &&
          page().textsUnder(id).includes(title),
      );
      if (row === undefined) throw new Error(`No conversation "${title}"`);
      realm.event({
        node: row,
        kind: "context_menu",
        x: 40,
        y: 60,
        priority: "discrete",
      });
      await settle();
    },
  };
}

export type ChatApp = Awaited<ReturnType<typeof launch>>;
