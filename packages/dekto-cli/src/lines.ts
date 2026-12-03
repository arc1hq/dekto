import { StringDecoder } from "node:string_decoder";
import { type ModuleVersions, runnerModules } from "./native-modules.js";

/** The version of the runner's line protocol this CLI speaks. */
export const LINE_PROTOCOL = 1;

/** One line the CLI writes to the runner's stdin. */
export type RunnerCommand =
  | {
      readonly type: "load";
      readonly session: number;
      readonly bundle: string;
      readonly assets?: string;
    }
  | { readonly type: "quit" };

const CONSOLE_LEVELS = ["log", "info", "warn", "error", "debug"] as const;
const STOP_REASONS = [
  "decode",
  "version",
  "apply",
  "engine",
  "out_of_memory",
] as const;

/** A `console` method of the app. */
export type ConsoleLevel = (typeof CONSOLE_LEVELS)[number];

/** Why JavaScript stopped. */
export type StopReason = (typeof STOP_REASONS)[number];

/** What a runner says it is. */
export interface RunnerVersions {
  /** The version of its package. */
  readonly runner: string;
  /** The op protocol it reads. */
  readonly protocol: number;
  /** The version of the host functions it has. */
  readonly hostInterface: number;
}

/** One line the runner writes to its stdout. `truncated` means it cut a long text. */
export type RunnerLine =
  | {
      readonly type: "hello";
      readonly lineProtocol: number;
      /** `null` if it does not state all of them, as another line protocol may not. */
      readonly versions: RunnerVersions | null;
      /**
       * Its native modules: none when it states no `modules`, as a runner older than native
       * modules does, and `null` when it states them in a shape this CLI does not read.
       */
      readonly modules: ModuleVersions | null;
    }
  | { readonly type: "window" }
  | {
      readonly type: "started" | "loaded" | "applied";
      readonly session: number;
    }
  | {
      readonly type: "load_failed";
      readonly session: number;
      readonly message: string;
      readonly truncated: boolean;
    }
  | {
      readonly type: "console";
      readonly session: number;
      readonly level: ConsoleLevel;
      readonly text: string;
      readonly truncated: boolean;
    }
  | {
      readonly type: "exception";
      readonly session: number;
      readonly message: string;
      readonly stack: string;
      readonly rejection: boolean;
      readonly truncated: boolean;
    }
  | {
      readonly type: "stopped";
      readonly session: number;
      readonly reason: StopReason;
      readonly detail: string;
      readonly truncated: boolean;
    }
  | {
      readonly type: "diagnostic";
      readonly text: string;
      readonly truncated: boolean;
    }
  | { readonly type: "bye" };

/** `command` as the bytes of one line. */
export function formatCommand(command: RunnerCommand): string {
  return `${JSON.stringify(command)}\n`;
}

/**
 * Parses one line of the runner's stdout. `null` means the line is not one this CLI knows:
 * free text, an unknown `type`, or a known one with a missing or mistyped member.
 */
export function parseRunnerLine(line: string): RunnerLine | null {
  let value: unknown;
  try {
    value = JSON.parse(line);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) return null;
  const members: Partial<Record<string, unknown>> = { ...value };
  const { session, message, text, stack, rejection, detail } = members;
  const truncated = members.truncated === true;
  switch (members.type) {
    case "hello": {
      const lineProtocol = members.line_protocol;
      return isVersionNumber(lineProtocol)
        ? {
            type: "hello",
            lineProtocol,
            versions: runnerVersions(members),
            modules: runnerModules(members.modules),
          }
        : null;
    }
    case "window":
      return { type: "window" };
    case "started":
    case "loaded":
    case "applied":
      return isSession(session) ? { type: members.type, session } : null;
    case "load_failed":
      return isSession(session) && typeof message === "string"
        ? { type: "load_failed", session, message, truncated }
        : null;
    case "console": {
      const level = CONSOLE_LEVELS.find((known) => known === members.level);
      return isSession(session) &&
        level !== undefined &&
        typeof text === "string"
        ? { type: "console", session, level, text, truncated }
        : null;
    }
    case "exception":
      return isSession(session) &&
        typeof message === "string" &&
        typeof stack === "string" &&
        typeof rejection === "boolean"
        ? { type: "exception", session, message, stack, rejection, truncated }
        : null;
    case "stopped": {
      const reason = STOP_REASONS.find((known) => known === members.reason);
      return isSession(session) &&
        reason !== undefined &&
        typeof detail === "string"
        ? { type: "stopped", session, reason, detail, truncated }
        : null;
    }
    case "diagnostic":
      return typeof text === "string"
        ? { type: "diagnostic", text, truncated }
        : null;
    case "bye":
      return { type: "bye" };
    default:
      return null;
  }
}

/**
 * The versions a runner states as `hello` and `dekto-runner --version --json` state them
 * (`runner`, `protocol`, `host_interface`), or `null` if one is missing or mistyped.
 */
export function runnerVersions(
  members: Partial<Record<string, unknown>>,
): RunnerVersions | null {
  const { runner, protocol, host_interface: hostInterface } = members;
  return typeof runner === "string" &&
    isVersionNumber(protocol) &&
    isVersionNumber(hostInterface)
    ? { runner, protocol, hostInterface }
    : null;
}

/** Whether `value` can be the number of a protocol or an interface. */
export function isVersionNumber(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value);
}

function isSession(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0;
}

/**
 * Splits a UTF-8 byte stream into lines at `\n` only. `node:readline` would also split at
 * U+2028 and U+2029, which JSON strings may hold unescaped.
 */
export class LineSplitter {
  readonly #decoder = new StringDecoder("utf8");
  #partial = "";

  /** The lines that `chunk` completes. */
  push(chunk: Buffer): string[] {
    const lines = this.#decoder.write(chunk).split("\n");
    const rest = lines.pop() ?? "";
    if (lines.length === 0) {
      this.#partial += rest;
      return lines;
    }
    lines[0] = this.#partial + lines[0];
    this.#partial = rest;
    return lines;
  }

  /** The unterminated last line, if the stream ended inside one. */
  end(): string[] {
    const last = this.#partial + this.#decoder.end();
    this.#partial = "";
    return last === "" ? [] : [last];
  }
}
