import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, onTestFinished, test } from "vitest";
import {
  DevRun,
  type InstalledCli,
  installCli,
  tansyFiles,
} from "./dev-run.test-helper.js";

// The built CLI with the real runner, real engines and the headless renderer in place of a
// window. Every wait is for printed text; the test asserts no time.

const ENTRY = "src/index.tsx";

/** What `cargo test` built: `tansy-runner --dev` without its window. */
const RUNNER = resolve(
  fileURLToPath(new URL("../../..", import.meta.url)),
  process.env.CARGO_TARGET_DIR ?? "target",
  "debug/tansy-runner-headless",
);

// `pnpm check` runs cargo first, so the runner must be there; a TypeScript run alone may
// have no Rust build.
const missing =
  !existsSync(RUNNER) && process.env.npm_lifecycle_event !== "check";

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

test("tansy dev drives the real runner", async ({ skip }) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: 'console.log("first", process.env.NODE_ENV);',
      ...tansyFiles(),
    },
    args: ["--title", "Real", "--width", "320"],
    runner: RUNNER,
  });
  onTestFinished(() => run.dispose());
  await run.printed("[log] first development");
  await run.printed(`Loaded ${ENTRY}.`);

  run.write(ENTRY, 'setInterval(() => {}, 1);\nconsole.warn("second");');
  await run.printed("[warn] second");
  await run.printed(`Reloaded ${ENTRY}.`);

  run.write(
    ENTRY,
    'function fail() {\n  throw new TypeError("row 2");\n}\nfail();',
  );
  await run.printed("Uncaught exception");
  await run.printed("TypeError: row 2");
  await run.printed(`at fail (${ENTRY}:2:`);

  run.write(ENTRY, "for (;;) {}");
  run.write(ENTRY, 'console.log("fixed");');
  await run.printed("[log] fixed");
  expect(run.output).not.toContain("[runner]");

  run.signal("SIGINT");
  expect(await run.ended).toEqual({ code: 130, signal: null });
});

test("the real runner refuses another tansy", async ({ skip }) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: 'console.log("first");',
      ...tansyFiles({ protocol: 1, hostInterface: 2 }),
    },
    runner: RUNNER,
  });
  onTestFinished(() => run.dispose());
  expect(await run.ended).toEqual({ code: 1, signal: null });
  expect(run.errorOutput).toContain(
    "needs protocol 1 with host interface 2; install",
  );
  expect(run.output).not.toContain("first");
});
