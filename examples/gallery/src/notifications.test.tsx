import { expect, test } from "vitest";
import type {
  HostApiErrorCode,
  NotificationContent,
  NotificationResponse,
  NotificationsMember,
} from "../../../packages/dekto/src/host.js";
import {
  cardBody,
  compileGallery,
  createGalleryRealm,
  pressCardButton,
  settleGallery,
} from "./gallery.test-helper.js";

// Card 47 drives the production `Notifications` facade; native is the host's two
// notification members, faked here, so the card's requests are the facade's real ones.
const script = await compileGallery();

const TITLE = "47 · Notifications";
const UNAVAILABLE =
  "Unavailable: notifications need a packaged .app. A bare runner (pnpm gallery, or dekto dev without its Dev.app wrapper) has no app identity for macOS to notify as.";
const NOTHING_YET = ["Last post: none", "Last click: none", "Last error: none"];

/** A request the card's facade sent to the host member, one per overload. */
type Request =
  | { readonly op: "listen" | "get_permission" | "request_permission" }
  | (NotificationContent & { readonly op: "post" });

/** How native answers one request: a value it resolves, or a code it rejects with. */
type Answer =
  | { readonly resolve: unknown }
  | { readonly reject: HostApiErrorCode };

interface HostOptions {
  /** Whether the host has the members; a runner before host interface 9 has neither. */
  readonly members?: boolean;
  /** The answer to `get_permission`; resolves `"undetermined"` when absent. */
  readonly permission?: Answer;
  /** The answer to `request_permission`; `permission`'s when absent. */
  readonly request?: Answer;
  /** The answer to `post`; resolves the request's id, or `"native-uuid"`, when absent. */
  readonly post?: Answer;
  /** The answer to `listen`; resolves `undefined` when absent. */
  readonly listen?: Answer;
}

/** What native answers `request` with under `options`. */
function answerOf(options: HostOptions, request: Request): Answer {
  const permission = options.permission ?? { resolve: "undetermined" };
  switch (request.op) {
    case "listen":
      return options.listen ?? { resolve: undefined };
    case "get_permission":
      return permission;
    case "request_permission":
      return options.request ?? permission;
    case "post":
      return options.post ?? { resolve: request.id ?? "native-uuid" };
  }
}

/**
 * The production gallery on a host whose `notifications` member records each request
 * and answers it as `options` says, rejecting an Error with the host's `code` as
 * native does. No request reaches macOS.
 */
async function gallery(options: HostOptions = {}) {
  const requests: Request[] = [];
  let listener: ((response: NotificationResponse) => void) | undefined;
  let registrations = 0;
  // One implementation serves every overload of the member's call signature.
  const notifications = ((request: Request) => {
    requests.push(request);
    const answer = answerOf(options, request);
    if ("reject" in answer)
      return Promise.reject(
        Object.assign(new Error(`notifications: ${answer.reject}`), {
          code: answer.reject,
        }),
      );
    return Promise.resolve(answer.resolve);
  }) as NotificationsMember;
  const realm = createGalleryRealm(script, {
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
  await settleGallery(realm);
  return {
    realm,
    requests,
    registrations: () => registrations,
    /** The card's texts below its title and caption. */
    shown: () => cardBody(realm.batches, TITLE),
    async press(label: string) {
      pressCardButton(realm, TITLE, label);
      await settleGallery(realm);
    },
    /** Native delivers a click on one of the app's notifications. */
    async click(response: NotificationResponse) {
      if (listener === undefined) throw new Error("No click listener");
      listener(response);
      await settleGallery(realm);
    },
  };
}

type Gallery = Awaited<ReturnType<typeof gallery>>;

function expectQuiet(runtime: Gallery) {
  expect(runtime.realm.errors).toEqual([]);
  expect(runtime.realm.caught).toEqual([]);
}

test("on a bare runner without the members the card says unavailable, explains why, and its buttons show the unavailable code", async () => {
  const runtime = await gallery({ members: false });
  expect(runtime.shown()).toEqual([
    "Permission: unavailable",
    UNAVAILABLE,
    ...NOTHING_YET,
  ]);
  await runtime.press("Request permission");
  expect(runtime.shown()).toEqual([
    "Permission: unavailable",
    UNAVAILABLE,
    "Last post: none",
    "Last click: none",
    "Last error: unavailable",
  ]);
  await runtime.press("Post");
  expect(runtime.shown()).toEqual([
    "Permission: unavailable",
    UNAVAILABLE,
    "Last post: refused",
    "Last click: none",
    "Last error: unavailable",
  ]);
  expectQuiet(runtime);
});

test("native's unavailable refusal of the permission read and of listen shows unavailable with its explanation, and nothing as an error", async () => {
  const runtime = await gallery({
    permission: { reject: "unavailable" },
    listen: { reject: "unavailable" },
  });
  expect(runtime.requests).toEqual([
    { op: "get_permission" },
    { op: "listen" },
  ]);
  expect(runtime.shown()).toEqual([
    "Permission: unavailable",
    UNAVAILABLE,
    ...NOTHING_YET,
  ]);
  expectQuiet(runtime);
});

test("on mount the card reads the permission without a prompt and registers one click listener; Request shows the answer", async () => {
  const runtime = await gallery({ request: { resolve: "granted" } });
  expect(runtime.requests).toEqual([
    { op: "get_permission" },
    { op: "listen" },
  ]);
  expect(runtime.registrations()).toBe(1);
  expect(runtime.shown()).toEqual(["Permission: undetermined", ...NOTHING_YET]);
  await runtime.press("Request permission");
  expect(runtime.requests.at(-1)).toEqual({ op: "request_permission" });
  expect(runtime.shown()).toEqual(["Permission: granted", ...NOTHING_YET]);
  expectQuiet(runtime);
});

test("a denied permission shows denied, and a post then shows the not_allowed refusal", async () => {
  const runtime = await gallery({
    permission: { resolve: "denied" },
    post: { reject: "not_allowed" },
  });
  expect(runtime.shown()[0]).toBe("Permission: denied");
  await runtime.press("Post");
  expect(runtime.shown()).toEqual([
    "Permission: denied",
    "Last post: refused",
    "Last click: none",
    "Last error: not_allowed",
  ]);
  expectQuiet(runtime);
});

test("with permission granted, Post sends title, subtitle, body, data and sound without an id, and shows the id native accepted", async () => {
  const runtime = await gallery({ permission: { resolve: "granted" } });
  expect(runtime.shown()[0]).toBe("Permission: granted");
  await runtime.press("Post");
  const post = runtime.requests.at(-1);
  expect(post).toEqual({
    op: "post",
    title: "Dekto gallery",
    subtitle: "Notifications card",
    body: "Post 1: click it and the card shows its id and data.",
    data: "post-1",
    sound: true,
  });
  expect(Reflect.ownKeys(post ?? {})).not.toContain("id");
  expect(runtime.shown()).toEqual([
    "Permission: granted",
    "Last post: native-uuid",
    "Last click: none",
    "Last error: none",
  ]);
  expectQuiet(runtime);
});

test("Post replace sends the fixed id each time with the next number, silently", async () => {
  const runtime = await gallery({ permission: { resolve: "granted" } });
  await runtime.press("Post replace");
  await runtime.press("Post replace");
  const posts = runtime.requests.filter((request) => request.op === "post");
  expect(posts).toEqual([
    {
      op: "post",
      title: "Dekto gallery",
      subtitle: "Replace",
      body: "Replacement 1: each press replaces the one before.",
      id: "gallery-replace",
      data: "replace-1",
    },
    {
      op: "post",
      title: "Dekto gallery",
      subtitle: "Replace",
      body: "Replacement 2: each press replaces the one before.",
      id: "gallery-replace",
      data: "replace-2",
    },
  ]);
  expect(runtime.shown()[1]).toBe("Last post: gallery-replace");
  expectQuiet(runtime);
});

test.each(["not_allowed", "rate_limited"] as const)(
  "a post native refuses as %s shows the refusal and its code",
  async (code) => {
    const runtime = await gallery({
      permission: { resolve: "granted" },
      post: { reject: code },
    });
    await runtime.press("Post");
    expect(runtime.shown()).toEqual([
      "Permission: granted",
      "Last post: refused",
      "Last click: none",
      `Last error: ${code}`,
    ]);
    expectQuiet(runtime);
  },
);

test("a refused permission read keeps the permission checking and shows its code", async () => {
  const runtime = await gallery({ permission: { reject: "rate_limited" } });
  expect(runtime.shown()).toEqual([
    "Permission: checking",
    "Last post: none",
    "Last click: none",
    "Last error: rate_limited",
  ]);
  expectQuiet(runtime);
});

test("a click shows its id and data, and a later click with no data replaces it", async () => {
  const runtime = await gallery();
  await runtime.click({ id: "gallery-replace", data: "replace-2" });
  expect(runtime.shown()).toEqual([
    "Permission: undetermined",
    "Last post: none",
    'Last click: {"id":"gallery-replace","data":"replace-2"}',
    "Last error: none",
  ]);
  await runtime.click({ id: "0b9f2c1e-click", data: null });
  expect(runtime.shown()[2]).toBe(
    'Last click: {"id":"0b9f2c1e-click","data":null}',
  );
  expectQuiet(runtime);
});
