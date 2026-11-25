import { parseArgs } from "node:util";

/** What `tansy --help` prints. */
export const HELP = `Usage: tansy dev [entry] [options]

Bundles the app, opens it in a window and reloads it on every save.

  entry                 module to start from (default: "tansy".entry in
                        package.json, else src/index.tsx)

Options
  --title <text>        window title
  --width <points>      window width
  --height <points>     window height
  --titlebar <style>    standard, transparent or transparent:<points>
  --runner <path>       runner binary (also TANSY_RUNNER)
  --help                print this text

Defaults for entry, title, width, height and titlebar come from the "tansy"
object in the app's package.json.

Keys while it runs: r reloads, q quits (Ctrl-C too).`;

/** The flags of `tansy dev`, as typed. */
export interface DevFlags {
  readonly entry?: string;
  readonly title?: string;
  readonly width?: string;
  readonly height?: string;
  readonly titlebar?: string;
  readonly runner?: string;
}

/** One parsed command line. */
export type Command =
  | { readonly type: "help" }
  | { readonly type: "dev"; readonly flags: DevFlags };

/** A command line that names something the CLI does not have. */
export class UsageError extends Error {
  override readonly name = "UsageError";
}

/**
 * Parses the arguments after the executable name. Unknown commands and flags, repeated
 * flags and surplus arguments throw a {@link UsageError}.
 */
export function parseCommand(argv: readonly string[]): Command {
  const parsed = parse(argv);
  const seen = new Set<string>();
  for (const token of parsed.tokens) {
    if (token.kind !== "option") continue;
    if (seen.has(token.name))
      throw new UsageError(`--${token.name} is given twice`);
    seen.add(token.name);
  }
  const { help, ...flags } = parsed.values;
  if (help === true) return { type: "help" };
  const [command, entry, surplus] = parsed.positionals;
  if (command === undefined) throw new UsageError("no command given");
  if (command !== "dev") throw new UsageError(`unknown command ${command}`);
  if (surplus !== undefined)
    throw new UsageError(`unexpected argument ${surplus}`);
  return {
    type: "dev",
    flags: { ...flags, ...(entry === undefined ? {} : { entry }) },
  };
}

function parse(argv: readonly string[]) {
  try {
    return parseArgs({
      args: [...argv],
      allowPositionals: true,
      strict: true,
      tokens: true,
      options: {
        help: { type: "boolean" },
        title: { type: "string" },
        width: { type: "string" },
        height: { type: "string" },
        titlebar: { type: "string" },
        runner: { type: "string" },
      },
    });
  } catch (error) {
    // Node reports an unknown flag or a missing value as an error with a readable message.
    throw new UsageError(error instanceof Error ? error.message : `${error}`);
  }
}
