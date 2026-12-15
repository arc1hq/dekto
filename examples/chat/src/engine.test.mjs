import { join } from "node:path";
import { expect, onTestFinished, test } from "vitest";
import {
  missing,
  runScripts,
} from "../../../packages/dekto-cli/src/real-runner.test-helper.ts";
import { temporaryDirectory } from "../../../packages/dekto-cli/src/temporary-directory.test-helper.ts";
import { writeFiles } from "../../../packages/dekto-cli/src/update.test-helper.ts";
import { bundle } from "../../../scripts/bundle.mjs";
import { startDemoServer } from "../demo-server.mjs";

// The other tests run in Node. These run where the app does: in Dekto's engine, with Dekto's
// `fetch`, against the demo server.

/** The production script of `entry`, as `pnpm chat` bundles the app. */
async function bundled(entry) {
  const { outputFiles = [] } = await bundle({
    entry,
    outfile: "/chat/app.js",
    write: false,
  });
  const script = outputFiles.find(({ path }) => path.endsWith("app.js"));
  if (script === undefined) throw new Error("no script");
  return script.text;
}

test.skipIf(missing)(
  "the app starts in the real engine",
  async () => {
    const app = await bundled(join(import.meta.dirname, "index.tsx"));
    const { problems } = await runScripts([
      `${app}\nsetTimeout(() => console.log("end"), 0);`,
    ]);
    expect(problems).toEqual([]);
  },
  30_000,
);

test.skipIf(missing)(
  "in the real engine a reply arrives, fails, breaks and is stopped",
  async () => {
    const server = await startDemoServer(0, 0.01);
    onTestFinished(() => {
      server.close();
      server.closeAllConnections();
    });
    const address = `http://127.0.0.1:${server.address().port}`;
    const directory = temporaryDirectory();
    writeFiles(directory, {
      "src/index.ts": `
        import { isDektoError } from ${JSON.stringify(join(import.meta.dirname, "../../../packages/dekto/src/errors.ts"))};
        import { readReply } from ${JSON.stringify(join(import.meta.dirname, "messages.ts"))};
        async function ask(content, address, stopAfter = Infinity) {
          const request = new AbortController();
          const pieces = [];
          const end = await readReply(
            {
              address, model: "claude-opus-5-5", apiKey: "a-key", signal: request.signal,
              turns: [{ role: "user", content }],
            },
            (piece) => {
              pieces.push(piece);
              if (pieces.length === stopAfter) request.abort();
            },
          ).catch((error) => [
            error.name, error.message, isDektoError(error) ? error.code : "",
          ]);
          console.log(JSON.stringify([content, pieces.join(""), end]));
        }
        async function run() {
          await ask("limit", ${JSON.stringify(address)});
          await ask("error", ${JSON.stringify(address)});
          await ask("busy", ${JSON.stringify(address)});
          await ask("break", ${JSON.stringify(address)});
          await ask("slow", ${JSON.stringify(address)}, 2);
          await ask("nobody", "http://127.0.0.1:1");
          console.log("end");
        }
        run();`,
    });
    const { texts, problems } = await runScripts([
      await bundled(join(directory, "src/index.ts")),
    ]);
    expect(problems).toEqual([]);
    expect(texts.map((text) => JSON.parse(text))).toEqual([
      [
        "limit",
        expect.stringMatching(/^A conversation is kept .* drawn again\. $/),
        "The reply reached its length limit.",
      ],
      ["error", "This reply ends in", ["Error", "Overloaded", ""]],
      ["busy", "", ["Error", "Overloaded (HTTP 529)", ""]],
      [
        "break",
        // What had arrived but was not read yet may go with the connection.
        expect.stringMatching(/^(This (reply (loses (its)?)?)?)?$/),
        [
          "TypeError",
          "Network request failed: the connection broke before the whole response had arrived",
          "connect",
        ],
      ],
      // Pieces that came in one chunk with the second are given before the stop is heard.
      [
        "slow",
        expect.stringMatching(/^A conversation /),
        ["AbortError", expect.any(String), ""],
      ],
      ["nobody", "", ["TypeError", expect.any(String), "connect"]],
    ]);
  },
  30_000,
);
