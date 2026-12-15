import type { AlertRequest, AlertResult } from "./host.js";
import { dispatchServiceCallback } from "./renderer.js";

export type { AlertResult, AlertServiceErrorCode } from "./host.js";

/**
 * A native button. Return presses the preferred button; without one it presses the first
 * button, unless that is a cancel or destructive one, and then Return does nothing.
 */
export interface AlertButton {
  text: string;
  /**
   * Escape presses `"cancel"`, which at most one button can be. `"destructive"` is for what
   * cannot be undone: macOS marks the button, and no Return and no Space presses it unless
   * the person first moves the keyboard focus to it.
   */
  style?: "default" | "cancel" | "destructive";
  /**
   * Return presses this button, wherever it stands. For one default-style button: a second
   * one, or one on a cancel or destructive button, is refused with a `TypeError`.
   */
  isPreferred?: boolean;
  onPress?: () => void;
}

/** Desktop alert options. Critical level does not imply destructive styling. */
export interface AlertOptions {
  level?: "info" | "warning" | "critical";
  onDismiss?: () => void;
  onError?: (error: Error) => void;
}

function exactObject(
  value: unknown,
  keys: readonly string[],
  path: string,
): void {
  if (typeof value !== "object" || value === null || Array.isArray(value))
    throw new TypeError(`${path} must be an object`);
  for (const key of Reflect.ownKeys(value)) {
    if (typeof key !== "string" || !keys.includes(key))
      throw new TypeError(`${path}: unsupported field ${String(key)}`);
  }
}

function callback(value: unknown, path: string): void {
  if (value !== undefined && typeof value !== "function")
    throw new TypeError(`${path} must be a function`);
}

function submit(
  title: string,
  message?: string,
  buttons?: readonly AlertButton[],
  options: AlertOptions = {},
  reportCallbackFailure = false,
): { completion: Promise<AlertResult>; onError: AlertOptions["onError"] } {
  exactObject(options, ["level", "onDismiss", "onError"], "Alert options");
  const { level = "info", onDismiss, onError } = options;
  callback(onDismiss, "onDismiss");
  callback(onError, "onError");
  if (buttons !== undefined && !Array.isArray(buttons))
    throw new TypeError("Alert buttons must be an array");
  const count = buttons?.length ?? 0;
  // dekto-core `MAX_ALERT_BUTTONS`, pinned by rust-constants.test.ts.
  if (count > 3) throw new TypeError("Alert accepts at most three buttons");
  const nativeButtons: AlertRequest["buttons"][number][] = [];
  const callbacks: ((() => void) | undefined)[] = [];
  let dismissCallback = onDismiss;
  let preferred: number | undefined;
  for (let index = 0; index < count; index++) {
    const button = buttons?.[index];
    exactObject(
      button,
      ["text", "style", "isPreferred", "onPress"],
      `Alert button ${index}`,
    );
    if (!button) throw new TypeError("Missing Alert button");
    const { text, style, isPreferred = false, onPress } = button;
    callback(onPress, "onPress");
    if (typeof isPreferred !== "boolean")
      throw new TypeError("isPreferred must be a boolean");
    if (isPreferred) {
      // Native refuses this style too, but names the host request's field, not this one.
      if (preferred !== undefined || (style ?? "default") !== "default")
        throw new TypeError(
          `Alert button ${index}: isPreferred is for one default-style button`,
        );
      preferred = index;
    }
    nativeButtons.push({ text, ...(style === undefined ? {} : { style }) });
    callbacks.push(onPress);
  }
  if (count === 0) nativeButtons.push({ text: "OK" });
  const host = globalThis.__dekto;
  const root = host.startup.roots[0];
  if (host.startup.roots.length !== 1 || root === undefined)
    throw new Error("Alert requires exactly one native startup root");
  // Throws what native refuses at once: `alert` lets that through, `show` rejects with it.
  const completion = host.alert({
    root,
    title,
    ...(message === undefined ? {} : { message }),
    buttons: nativeButtons,
    level,
    ...(preferred === undefined ? {} : { preferred }),
  });
  const result = completion.then((result) => {
    const selected =
      result.kind === "button" ? callbacks[result.index] : dismissCallback;
    // Release snapshots before user code can open another alert or throw.
    callbacks.length = 0;
    dismissCallback = undefined;
    if (selected) {
      try {
        dispatchServiceCallback(selected);
      } catch (error) {
        if (!reportCallbackFailure) throw error;
        host.caught(error);
        console.error("Dekto Alert callback failed", error);
      }
    }
    return result;
  });
  return { completion: result, onError };
}

/** Imperative native alerts for the sole startup window; calls during render are unsupported. */
export const Alert = {
  /** Throws on invalid input or while another alert is up; callbacks run when it ends. */
  alert(
    title: string,
    message?: string,
    buttons?: readonly AlertButton[],
    options?: AlertOptions,
  ): void {
    const { completion, onError } = submit(
      title,
      message,
      buttons,
      options,
      true,
    );
    void completion.catch((error: unknown) => {
      globalThis.__dekto.caught(error);
      if (onError) {
        try {
          dispatchServiceCallback(() => onError(error as Error));
        } catch (callbackError) {
          globalThis.__dekto.caught(callbackError);
          console.error("Dekto Alert callback failed", callbackError);
        }
      } else console.error("Dekto Alert failed", error);
    });
  },
  /**
   * Resolves how the alert ended, after the callback ran. Never throws: what `alert` throws
   * for, invalid input or another alert that is up, rejects the Promise.
   */
  // async turns every synchronous throw, the host's admission included, into a rejection.
  async show(
    title: string,
    message?: string,
    buttons?: readonly AlertButton[],
    options?: AlertOptions,
  ): Promise<AlertResult> {
    return submit(title, message, buttons, options).completion;
  },
};
