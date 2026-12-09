import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type {
  HostApiErrorCode,
  NotificationResponse,
  NotificationsMember,
} from "./host.js";
import type { Notifications } from "./notifications.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { readRepoFile } from "./rust-constants.test-helper.js";

const code = await compile(`
  import { createElement as h, useState } from "react";
  import {
    createRoot,
    Notifications,
    Text,
    useNotificationResponse,
  } from "./src/index.ts";
  const handled = [];
  let rerender;
  function Inbox() {
    const [last, setLast] = useState("none");
    const [round, setRound] = useState(0);
    rerender = () => setRound((value) => value + 1);
    useNotificationResponse((response) => {
      handled.push([round, response.id, response.data]);
      setLast(response.id);
    });
    return h(Text, null, "last " + last);
  }
  let root;
  globalThis.api = {
    Notifications,
    handled,
    mount() { root = createRoot(0); root.render(h(Inbox)); },
    rerender() { rerender(); },
    unmount() { root.render(null); },
  };
`);

interface Api {
  readonly Notifications: typeof Notifications;
  readonly handled: readonly (readonly [number, string, string | null])[];
  mount(): void;
  rerender(): void;
  unmount(): void;
}

/** A request the fake member received, as the facade built it. */
type Request = Parameters<NotificationsMember>[0];

/** An Error carrying a host code, as native constructs one. */
function coded(errorCode: HostApiErrorCode): Error {
  return Object.assign(new Error(`notifications: ${errorCode}`), {
    code: errorCode,
  });
}

interface RuntimeOptions {
  /** Whether the host has the two members (a runner before host interface 9 lacks them). */
  readonly members?: boolean;
  /**
   * What the member does with a request: return a value or a Promise, or throw, as
   * native admission does synchronously. Resolves `undefined` when absent.
   */
  readonly answer?: (request: Request) => unknown;
}

/** A bundle whose host serves the notifications members through `answer`. */
function runtime(options: RuntimeOptions = {}) {
  const requests: Request[] = [];
  let listener: ((response: NotificationResponse) => void) | undefined;
  let registrations = 0;
  // One implementation serves every overload of the member's call signature.
  const notifications = ((request: Request) => {
    requests.push(request);
    const answer = options.answer?.(request);
    return answer instanceof Promise ? answer : Promise.resolve(answer);
  }) as NotificationsMember;
  const realm = createRealm(code, {
    settle: true,
    services: () =>
      options.members === false
        ? {}
        : {
            notifications,
            listenNotifications(callback) {
              registrations++;
              listener = callback;
            },
          },
  });
  return {
    api: realm.globals.api as Api,
    realm,
    requests,
    registrations: () => registrations,
    /** One native turn that delivers a click, then runs the queue. */
    click(response: NotificationResponse) {
      listener?.(response);
      realm.drain();
    },
  };
}

/** Lets settled host Promises reach the facade's handlers. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 4; turn++) await Promise.resolve();
}

test("getPermission sends only its op and resolves native's answer", async () => {
  const { api, requests } = runtime({ answer: () => "undetermined" });
  await expect(api.Notifications.getPermission()).resolves.toBe("undetermined");
  expect(requests).toEqual([{ op: "get_permission" }]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual(["op"]);
});

test("without the host members getPermission resolves unavailable and the others reject it", async () => {
  const { api } = runtime({ members: false });
  await expect(api.Notifications.getPermission()).resolves.toBe("unavailable");
  const unavailable = expect.objectContaining({
    name: "Error",
    code: "unavailable",
  });
  await expect(api.Notifications.requestPermission()).rejects.toEqual(
    unavailable,
  );
  await expect(api.Notifications.post({ title: "Hi" })).rejects.toEqual(
    unavailable,
  );
});

test.each([true, false])(
  "getPermission resolves unavailable for native's unavailable refusal (synchronous %s)",
  async (synchronous) => {
    const refusal = coded("unavailable");
    const { api, requests } = runtime({
      answer: () => {
        if (synchronous) throw refusal;
        return Promise.reject(refusal);
      },
    });
    await expect(api.Notifications.getPermission()).resolves.toBe(
      "unavailable",
    );
    expect(requests).toHaveLength(1);
  },
);

const REFUSALS: readonly HostApiErrorCode[] = [
  "rate_limited",
  "busy",
  "not_ready",
  "stopped",
  "notification_failed",
];

for (const errorCode of REFUSALS)
  for (const synchronous of [true, false])
    test(`${synchronous ? "a synchronous host throw" : "a host rejection"} of ${errorCode} rejects each call with the host's own error`, async () => {
      const refusal = coded(errorCode);
      const { api } = runtime({
        answer: () => {
          if (synchronous) throw refusal;
          return Promise.reject(refusal);
        },
      });
      const calls = [
        () => api.Notifications.getPermission(),
        () => api.Notifications.requestPermission(),
        () => api.Notifications.post({ title: "Hi" }),
      ];
      for (const call of calls) {
        let completion: Promise<unknown> | undefined;
        expect(() => {
          completion = call();
        }).not.toThrow();
        await expect(completion).rejects.toBe(refusal);
      }
    });

test("requestPermission sends only its op and resolves native's answer", async () => {
  const { api, requests } = runtime({ answer: () => "granted" });
  await expect(api.Notifications.requestPermission()).resolves.toBe("granted");
  expect(requests).toEqual([{ op: "request_permission" }]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual(["op"]);
});

test("requestPermission rejects native's unavailable rather than resolving it", async () => {
  const refusal = coded("unavailable");
  const { api } = runtime({ answer: () => Promise.reject(refusal) });
  await expect(api.Notifications.requestPermission()).rejects.toBe(refusal);
});

test("post sends the op and the given fields only, and resolves the posted id", async () => {
  const { api, requests } = runtime({ answer: () => "native-id" });
  await expect(api.Notifications.post({ title: "Hi" })).resolves.toBe(
    "native-id",
  );
  await api.Notifications.post({
    title: "Ada",
    subtitle: "Chat",
    body: "Lunch?",
    id: "chat-7",
    data: "7",
    sound: false,
  });
  // An optional field whose value is undefined is left out, not sent as undefined.
  await api.Notifications.post({
    title: "Bo",
    body: undefined,
    sound: undefined,
  } as unknown as Parameters<typeof api.Notifications.post>[0]);
  expect(requests.map((request) => Reflect.ownKeys(request))).toEqual([
    ["op", "title"],
    ["op", "title", "subtitle", "body", "id", "data", "sound"],
    ["op", "title"],
  ]);
  expect(requests[1]).toEqual({
    op: "post",
    title: "Ada",
    subtitle: "Chat",
    body: "Lunch?",
    id: "chat-7",
    data: "7",
    sound: false,
  });
});

test("post reads each content getter once", async () => {
  const { api, requests } = runtime({ answer: () => "id" });
  let reads = 0;
  await api.Notifications.post({
    get title() {
      reads++;
      return "Hi";
    },
  });
  expect(reads).toBe(1);
  expect(requests).toEqual([{ op: "post", title: "Hi" }]);
});

test.each([
  ["an unknown key", { title: "Hi", badge: 1 }],
  ["an op key", { title: "Hi", op: "listen" }],
  ["a symbol key", { title: "Hi", [Symbol("extra")]: 1 }],
  [
    "a non-enumerable key",
    Object.defineProperty({ title: "Hi" }, "badge", { value: 1 }),
  ],
  ["null", null],
  ["a string", "Hi"],
])(
  "post rejects content with %s as invalid_argument before sending",
  async (_, content) => {
    const { api, requests } = runtime({ answer: () => "id" });
    let completion: Promise<string> | undefined;
    expect(() => {
      completion = api.Notifications.post(
        content as unknown as Parameters<typeof api.Notifications.post>[0],
      );
    }).not.toThrow();
    await expect(completion).rejects.toEqual(
      expect.objectContaining({ name: "TypeError", code: "invalid_argument" }),
    );
    expect(requests).toEqual([]);
  },
);

test.each(["not_allowed", "notification_failed"] as const)(
  "post rejects with native's %s error as it is",
  async (errorCode) => {
    const refusal = coded(errorCode);
    const { api } = runtime({ answer: () => Promise.reject(refusal) });
    await expect(api.Notifications.post({ title: "Hi" })).rejects.toBe(refusal);
    await expect(
      api.Notifications.post({ title: "Hi" }),
    ).rejects.toHaveProperty("code", errorCode);
  },
);

test("the first response listener registers the callback and sends listen, once", async () => {
  const { api, requests, registrations, click } = runtime();
  const heard: NotificationResponse[] = [];
  const subscription = api.Notifications.addResponseListener((response) =>
    heard.push(response),
  );
  expect(registrations()).toBe(1);
  expect(requests).toEqual([{ op: "listen" }]);
  expect(Reflect.ownKeys(requests[0] ?? {})).toEqual(["op"]);
  await settle();
  api.Notifications.addResponseListener(() => {});
  expect(registrations()).toBe(1);
  expect(requests).toHaveLength(1);
  const response = { id: "chat-7", data: "7" };
  click(response);
  expect(heard).toEqual([response]);
  subscription.remove();
  subscription.remove();
  click({ id: "chat-8", data: null });
  expect(heard).toEqual([response]);
});

test("each response subscription is separate, even for the same function", () => {
  const { api, click } = runtime();
  const heard: string[] = [];
  const listener = (response: NotificationResponse) => heard.push(response.id);
  const first = api.Notifications.addResponseListener(listener);
  api.Notifications.addResponseListener(listener);
  click({ id: "a", data: null });
  first.remove();
  click({ id: "b", data: null });
  expect(heard).toEqual(["a", "a", "b"]);
});

test.each([[undefined], [null], [{}], ["listener"]])(
  "a response listener that is not a function (%j) throws invalid_argument",
  (value) => {
    const { api, requests, registrations } = runtime();
    expect(() =>
      api.Notifications.addResponseListener(
        value as unknown as (response: NotificationResponse) => void,
      ),
    ).toThrow(
      expect.objectContaining({ name: "TypeError", code: "invalid_argument" }),
    );
    expect(registrations()).toBe(0);
    expect(requests).toEqual([]);
  },
);

test("without the host members a response listener subscribes nothing and throws nothing", () => {
  const { api, realm } = runtime({ members: false });
  const subscription = api.Notifications.addResponseListener(() => {});
  expect(() => subscription.remove()).not.toThrow();
  expect(realm.errors).toEqual([]);
});

test("listen refused as unavailable is final: not reported, not sent again", async () => {
  const { api, requests, realm } = runtime({
    answer: () => Promise.reject(coded("unavailable")),
  });
  api.Notifications.addResponseListener(() => {});
  await settle();
  api.Notifications.addResponseListener(() => {});
  await settle();
  expect(requests).toEqual([{ op: "listen" }]);
  expect(realm.caught).toEqual([]);
  expect(realm.errors).toEqual([]);
});

test("listen refused otherwise is reported once, and the next listener asks again", async () => {
  const refusal = coded("not_ready");
  let refusals = 1;
  const { api, requests, realm } = runtime({
    answer: () => {
      if (refusals-- > 0) throw refusal;
      return undefined;
    },
  });
  expect(() => api.Notifications.addResponseListener(() => {})).not.toThrow();
  await settle();
  expect(realm.caught).toEqual([refusal]);
  expect(realm.errors).toEqual([
    ["Dekto Notifications listen failed", refusal],
  ]);
  api.Notifications.addResponseListener(() => {});
  await settle();
  api.Notifications.addResponseListener(() => {});
  await settle();
  expect(requests).toEqual([{ op: "listen" }, { op: "listen" }]);
  expect(realm.errors).toHaveLength(1);
});

test("a throwing response listener is reported and the others still hear the click", () => {
  const { api, click, realm } = runtime();
  const failure = new Error("listener failed");
  const heard: string[] = [];
  api.Notifications.addResponseListener(() => {
    throw failure;
  });
  api.Notifications.addResponseListener((response) => heard.push(response.id));
  click({ id: "a", data: null });
  expect(heard).toEqual(["a"]);
  expect(realm.caught).toEqual([failure]);
  expect(realm.errors).toEqual([
    ["Dekto Notifications listener failed", failure],
  ]);
});

test("useNotificationResponse subscribes once, calls the latest handler and stops at unmount", () => {
  const { api, click, realm, requests, registrations } = runtime();
  api.mount();
  realm.drain();
  expect(registrations()).toBe(1);
  expect(requests).toEqual([{ op: "listen" }]);
  api.rerender();
  realm.drain();
  api.rerender();
  realm.drain();
  click({ id: "chat-7", data: "7" });
  // Rendered twice more, the component's handler is the third; nothing subscribed anew.
  expect(api.handled).toEqual([[2, "chat-7", "7"]]);
  expect(registrations()).toBe(1);
  expect(requests).toHaveLength(1);
  expect(JSON.stringify(realm.batches.at(-1))).toContain("last chat-7");
  api.unmount();
  realm.drain();
  click({ id: "chat-8", data: null });
  expect(api.handled).toHaveLength(1);
  expect(realm.errors).toEqual([]);
});

test("HostApiErrorCode lists every code dekto-core's HostApiError spells", () => {
  const rust = readRepoFile("crates/dekto-core/src/host_api.rs");
  const spelled = [...rust.matchAll(/^\s*Self::\w+ => "(\w+)",$/gm)].map(
    (match) => match[1],
  );
  expect(spelled).toContain("notification_failed");
  const host = readFileSync(new URL("./host.ts", import.meta.url), "utf8");
  const union = /export type HostApiErrorCode =([^;]*);/.exec(host)?.[1] ?? "";
  const listed = [...union.matchAll(/"(\w+)"/g)].map((match) => match[1]);
  expect(spelled.filter((name) => !listed.includes(name))).toEqual([]);
});

test("the Notifications facade stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    `${fixed}\nexport { Notifications, useNotificationResponse } from './notifications.ts';`,
    { hostPlugins: false },
  );
  expect(baseline.code).not.toContain("listenNotifications");
  expectWithinBudget(
    "notificationsFacade",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["notifications.ts"], "listenNotifications");
  await expectUnused(full, ["notifications.ts"], "request_permission");
});
