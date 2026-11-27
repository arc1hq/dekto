import type { AlertRequest, AlertResult } from "./host.js";
import { dispatchServiceCallback } from "./renderer.js";

export type { AlertResult, AlertServiceErrorCode } from "./host.js";

/** A native button; order determines the Return default (first button). */
export interface AlertButton {
  text: string;
  style?: "default" | "cancel";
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
  // tansy-core `MAX_ALERT_BUTTONS`, pinned by rust-constants.test.ts.
  if (count > 3) throw new TypeError("Alert accepts at most three buttons");
  const nativeButtons: AlertRequest["buttons"][number][] = [];
  const callbacks: ((() => void) | undefined)[] = [];
  let dismissCallback = onDismiss;
  for (let index = 0; index < count; index++) {
    const button = buttons?.[index];
    exactObject(button, ["text", "style", "onPress"], `Alert button ${index}`);
    if (!button) throw new TypeError("Missing Alert button");
    const { text, style, onPress } = button;
    callback(onPress, "onPress");
    nativeButtons.push({ text, ...(style === undefined ? {} : { style }) });
    callbacks.push(onPress);
  }
  if (count === 0) nativeButtons.push({ text: "OK" });
  const host = globalThis.__tansy;
  const root = host.startup.roots[0];
  if (host.startup.roots.length !== 1 || root === undefined)
    throw new Error("Alert requires exactly one native startup root");
  // Admission and native validation intentionally happen before constructing a
  // public Promise: both facades must throw synchronous admission failures.
  const completion = host.alert({
    root,
    title,
    ...(message === undefined ? {} : { message }),
    buttons: nativeButtons,
    level,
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
        console.error("Tansy Alert callback failed", error);
      }
    }
    return result;
  });
  return { completion: result, onError };
}

/** Imperative native alerts for the sole startup window; calls during render are unsupported. */
export const Alert = {
  /** Throws on admission failure; invokes callbacks on native completion. */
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
      globalThis.__tansy.caught(error);
      if (onError) {
        try {
          dispatchServiceCallback(() => onError(error as Error));
        } catch (callbackError) {
          globalThis.__tansy.caught(callbackError);
          console.error("Tansy Alert callback failed", callbackError);
        }
      } else console.error("Tansy Alert failed", error);
    });
  },
  /** Throws on admission failure; callbacks run before the returned Promise settles. */
  show(
    title: string,
    message?: string,
    buttons?: readonly AlertButton[],
    options?: AlertOptions,
  ): Promise<AlertResult> {
    return submit(title, message, buttons, options).completion;
  },
};
