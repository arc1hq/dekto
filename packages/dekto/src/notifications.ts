import { useEffect, useInsertionEffect, useRef } from "react";
import {
  checkListener,
  type EnvironmentSubscription,
  environmentError,
} from "./environment.js";
import type {
  HostApiErrorCode,
  NotificationContent,
  NotificationPermission,
  NotificationResponse,
  NotificationsMember,
} from "./host.js";

export type {
  NotificationContent,
  NotificationPermission,
  NotificationResponse,
} from "./host.js";

/** What a refused `Notifications` call rejects with. */
export interface NotificationError extends Error {
  readonly code: HostApiErrorCode;
}

/** The content keys a post may carry; native refuses any other. */
const FIELDS = ["title", "subtitle", "body", "id", "data", "sound"] as const;

/** The host member, read at each call. Native checks every field and limit. */
function host(): NotificationsMember {
  const member = globalThis.__dekto.notifications;
  if (member === undefined)
    throw environmentError(
      "unavailable",
      "Notifications: this runner has no notifications",
    );
  return member;
}

function codeOf(error: unknown): unknown {
  return typeof error === "object" && error !== null && "code" in error
    ? error.code
    : undefined;
}

interface Entry {
  readonly listener: (response: NotificationResponse) => void;
  active: boolean;
}

const entries = new Set<Entry>();

let registered = false;

/** Whether this session sent `listen` and native has not refused it but as unavailable. */
let listening = false;

function deliver(response: NotificationResponse): void {
  // Listeners added during this pass wait for the next click; listeners removed before
  // their turn are skipped through the active flag.
  for (const entry of [...entries]) {
    if (!entry.active) continue;
    try {
      entry.listener(response);
    } catch (error) {
      // A heap-exhaustion value stops the session inside caught.
      globalThis.__dekto.caught(error);
      console.error("Dekto Notifications listener failed", error);
    }
  }
}

/**
 * Asks native to install the notification centre, which routes clicks to this process.
 * `unavailable` is final for the process, so it is not asked again; any other refusal
 * (such as `not_ready` before the first render) is reported, and the next listener asks
 * again.
 */
function listen(member: NotificationsMember): void {
  if (listening) return;
  listening = true;
  // async turns the host's synchronous admission throws into rejections.
  void (async () => member({ op: "listen" }))().catch((error: unknown) => {
    if (codeOf(error) === "unavailable") return;
    listening = false;
    globalThis.__dekto.caught(error);
    console.error("Dekto Notifications listen failed", error);
  });
}

function subscribe(
  listener: (response: NotificationResponse) => void,
): () => void {
  const { notifications, listenNotifications } = globalThis.__dekto;
  // A runner before host interface 9 has neither member and never delivers a click.
  if (notifications === undefined || listenNotifications === undefined)
    return () => {};
  if (!registered) {
    // host.listenNotifications replaces a single callback, so this module owns it.
    listenNotifications(deliver);
    registered = true;
  }
  listen(notifications);
  const entry: Entry = { listener, active: true };
  entries.add(entry);
  return () => {
    if (!entry.active) return;
    entry.active = false;
    entries.delete(entry);
  };
}

/**
 * macOS notifications for the whole app. They work inside a `.app` only: a bare runner
 * answers `"unavailable"`. Nothing here shows a prompt except `requestPermission`.
 */
export const Notifications = {
  /**
   * The permission, without a prompt. Resolves `"unavailable"`, never rejects that
   * code, where notifications cannot work, so it serves as the feature check.
   */
  async getPermission(): Promise<NotificationPermission> {
    try {
      return await host()({ op: "get_permission" });
    } catch (error) {
      if (codeOf(error) === "unavailable") return "unavailable";
      throw error;
    }
  },
  /**
   * Shows the system prompt while the permission is `"undetermined"`; otherwise resolves
   * the current answer without one. Rejects `unavailable` where notifications cannot work.
   */
  async requestPermission(): Promise<NotificationPermission> {
    return host()({ op: "request_permission" });
  },
  /**
   * Posts a notification and resolves its id once macOS accepted it. Never prompts:
   * rejects `not_allowed` unless the permission is `"granted"`. A content key other
   * than the six it documents rejects `invalid_argument` before anything is sent.
   */
  async post(content: NotificationContent): Promise<string> {
    if (typeof content !== "object" || content === null)
      throw environmentError(
        "invalid_argument",
        "Notifications.post: content must be an object",
      );
    for (const key of Reflect.ownKeys(content))
      if (!FIELDS.some((field) => field === key))
        throw environmentError(
          "invalid_argument",
          `Notifications.post: unsupported field ${String(key)}`,
        );
    const member = host();
    // Each getter runs once; an absent field is left out, since native refuses a key
    // whose value has the wrong type.
    const { title, subtitle, body, id, data, sound } = content;
    return member({
      op: "post",
      title,
      ...(subtitle === undefined ? {} : { subtitle }),
      ...(body === undefined ? {} : { body }),
      ...(id === undefined ? {} : { id }),
      ...(data === undefined ? {} : { data }),
      ...(sound === undefined ? {} : { sound }),
    });
  },
  /**
   * Calls `listener` for each later click on one of this app's notifications, after
   * the listeners added before it; whichever session posted it. Each call adds a
   * separate subscription, even for the same function. The first one asks native to
   * route clicks to this process. On a runner without notifications it subscribes
   * nothing.
   */
  addResponseListener(
    listener: (response: NotificationResponse) => void,
  ): EnvironmentSubscription {
    checkListener(listener);
    return { remove: subscribe(listener) };
  },
};

/**
 * Calls `handler` for each click on one of this app's notifications while the component
 * is mounted. The latest handler is called; a new one each render subscribes nothing new.
 */
export function useNotificationResponse(
  handler: (response: NotificationResponse) => void,
): void {
  const latest = useRef(handler);
  useInsertionEffect(() => {
    latest.current = handler;
  });
  useEffect(() => subscribe((response) => latest.current(response)), []);
}
