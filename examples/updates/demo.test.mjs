import { spawnSync } from "node:child_process";
import { createPrivateKey, createPublicKey, verify } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, test } from "vitest";

// The demo with the real built CLI, in temporary directories; no runner, window or network.

const EXAMPLE = fileURLToPath(new URL(".", import.meta.url));
const DEMO = join(EXAMPLE, "demo.mjs");
const APP = "dev.dekto.example.updates";
const COMMAND = "  cargo run --release -p dekto-runner -- ";

// `pnpm check` builds the CLI first, so it must be there; a vitest run alone may have none.
const missing =
  !existsSync(join(EXAMPLE, "node_modules/dekto-cli/dist/main.js")) &&
  process.env.npm_lifecycle_event !== "check";

/** Every output of the demo in this file, to look for the private key in. */
const outputs = [];

function demo(...args) {
  const result = spawnSync(process.execPath, [DEMO, ...args], {
    cwd: tmpdir(),
    encoding: "utf8",
  });
  outputs.push(result.stdout, result.stderr);
  return result;
}

/** The runner arguments of the command line setup printed, split as a shell would. */
function printedArguments(stdout) {
  const line = stdout.split("\n").find((text) => text.startsWith(COMMAND));
  expect(line).toBeDefined();
  return [...line.slice(COMMAND.length).matchAll(/'([^']*)'|(\S+)/g)].map(
    ([, quoted, plain]) => quoted ?? plain,
  );
}

/** The value after `flag` in `args`, which holds it once. */
function flag(args, name) {
  expect(args.filter((arg) => arg === name)).toHaveLength(1);
  return args[args.indexOf(name) + 1];
}

const printedKey = (stdout) => /^Public key: (\S+)$/m.exec(stdout)?.[1];

const read = (path) => readFileSync(path, "utf8");

const manifestOf = (dir, sequence) =>
  JSON.parse(read(join(dir, "source", String(sequence), "manifest.json")));

/** Whether `key`, as the runner takes it, verifies package `sequence`'s signature. */
function verifies(dir, sequence, key) {
  const publicKey = createPublicKey({
    key: {
      kty: "OKP",
      crv: "Ed25519",
      x: Buffer.from(key, "base64").toString("base64url"),
    },
    format: "jwk",
  });
  const directory = join(dir, "source", String(sequence));
  return verify(
    null,
    readFileSync(join(directory, "manifest.json")),
    publicKey,
    Buffer.from(read(join(directory, "manifest.sig")).trim(), "base64"),
  );
}

describe.skipIf(missing)("the updates demo", () => {
  let temporary;
  let dir;
  let setup;

  beforeAll(() => {
    temporary = mkdtempSync(join(tmpdir(), "dekto-demo-"));
    dir = join(temporary, "demo");
    setup = demo("setup", "--dir", dir);
  });

  afterAll(() => rmSync(temporary, { recursive: true, force: true }));

  test("setup publishes packages 1 and 2 of the example's app, latest.json naming 2", () => {
    expect(setup.stderr).toBe("");
    expect(setup.status).toBe(0);
    expect(read(join(dir, "source/latest.json"))).toBe(
      '{"format":1,"sequence":2,"path":"2"}\n',
    );
    for (const sequence of [1, 2]) {
      expect(manifestOf(dir, sequence)).toMatchObject({ app: APP, sequence });
      expect(
        existsSync(join(dir, "source", String(sequence), "manifest.sig")),
      ).toBe(true);
    }
    // Two entries, so two different bundles, not one bundle under two numbers.
    expect(manifestOf(dir, 2).bundle.sha256).not.toBe(
      manifestOf(dir, 1).bundle.sha256,
    );
    expect(statSync(join(dir, "update.pem")).mode & 0o777).toBe(0o600);
  });

  test("the printed runner command embeds package 1 with every update flag", () => {
    const args = printedArguments(setup.stdout);
    expect(args[0]).toBe(join(dir, "source/1"));
    expect(flag(args, "--update-app")).toBe(APP);
    expect(flag(args, "--update-key")).toBe(printedKey(setup.stdout));
    expect(flag(args, "--update-store")).toBe(join(dir, "store"));
    expect(flag(args, "--update-source")).toBe(join(dir, "source"));
  });

  test("the public key it prints verifies package 2's signature of its manifest", () => {
    const key = printedKey(setup.stdout);
    expect(key).toMatch(/^[A-Za-z0-9+/]{43}=$/);
    expect(verifies(dir, 2, key)).toBe(true);
    expect(verifies(dir, 1, key)).toBe(true);
  });

  test("a second setup refuses with status 2 and changes nothing", () => {
    const before = read(join(dir, "update.pem"));
    const second = demo("setup", "--dir", dir);
    expect(second.status).toBe(2);
    expect(second.stdout).toBe("");
    expect(second.stderr).toMatch(/^demo: .* already exists; .*--fresh.*\n$/);
    expect(read(join(dir, "update.pem"))).toBe(before);
    expect(readdirSync(join(dir, "source")).sort()).toEqual([
      "1",
      "2",
      "latest.json",
    ]);
  });

  test("publish builds the entry as the next sequence into the same source", () => {
    const published = demo("publish", "src/broken.tsx", "--dir", dir);
    expect(published.stderr).toBe("");
    expect(published.status).toBe(0);
    expect(read(join(dir, "source/latest.json"))).toBe(
      '{"format":1,"sequence":3,"path":"3"}\n',
    );
    expect(manifestOf(dir, 3)).toMatchObject({ app: APP, sequence: 3 });
    expect(verifies(dir, 3, printedKey(setup.stdout))).toBe(true);
  });

  test("a CLI command that fails is reported as one line with its stderr", () => {
    const failed = demo("publish", "src/missing.tsx", "--dir", dir);
    expect(failed.status).toBe(1);
    expect(failed.stderr).toMatch(
      /^demo: dekto build failed: dekto: the entry .*src\/missing\.tsx is not a file;[^\n]*\n$/,
    );
  });

  test("setup --fresh replaces its own directory and nothing beside it", () => {
    const own = join(temporary, "own");
    expect(demo("setup", "--dir", own).status).toBe(0);
    writeFileSync(join(own, "left-over"), "");
    writeFileSync(join(temporary, "sibling"), "kept");
    const fresh = demo("setup", "--fresh", "--dir", own);
    expect(fresh.status).toBe(0);
    expect(existsSync(join(own, "left-over"))).toBe(false);
    expect(read(join(temporary, "sibling"))).toBe("kept");
    expect(verifies(own, 2, printedKey(fresh.stdout))).toBe(true);
  });

  test("setup --fresh refuses a directory it did not make, and a symlink to one it did", () => {
    const foreign = join(temporary, "foreign");
    mkdirSync(foreign);
    writeFileSync(join(foreign, "keep"), "mine");
    const refused = demo("setup", "--fresh", "--dir", foreign);
    expect(refused.status).toBe(2);
    expect(refused.stderr).toMatch(
      /^demo: .* this demo did not make it[^\n]*\n$/,
    );
    expect(readdirSync(foreign)).toEqual(["keep"]);

    const link = join(temporary, "link");
    symlinkSync(dir, link);
    const linked = demo("setup", "--fresh", "--dir", link);
    expect(linked.status).toBe(2);
    expect(linked.stderr).toMatch(/^demo: .* not a directory[^\n]*\n$/);
    expect(existsSync(join(dir, "source/latest.json"))).toBe(true);
  });

  test("run sets up a missing directory and starts the runner with the printed arguments", () => {
    const runner = join(temporary, "runner");
    writeFileSync(
      runner,
      `#!/bin/sh\nfor arg in "$@"; do printf '%s\\n' "$arg"; done > "$0.args"\nexit 3\n`,
    );
    chmodSync(runner, 0o755);
    const fresh = join(temporary, "run");
    const ran = demo("run", "--runner", runner, "--dir", fresh);
    // The runner's exit status is the demo's.
    expect(ran.status).toBe(3);
    expect(read(join(fresh, "source/latest.json"))).toBe(
      '{"format":1,"sequence":2,"path":"2"}\n',
    );
    expect(read(`${runner}.args`)).toBe(
      `${printedArguments(ran.stdout).join("\n")}\n`,
    );
  });

  test("a command line it cannot use is one line and status 2", () => {
    const wrong = demo("deploy", "--dir", dir);
    expect(wrong.status).toBe(2);
    expect(wrong.stderr).toBe(
      "demo: deploy is not a command\nRun node examples/updates/demo.mjs --help for usage.\n",
    );
  });

  test.each([
    ["is not installed", "the dekto CLI is not installed; run pnpm install"],
    [
      "is not built",
      "the dekto CLI is not built; run pnpm build at the repo root first",
    ],
  ])("a CLI that %s is one line, before anything is made", (state, line) => {
    // A copy of the script resolves the CLI beside itself, where there is none.
    const copy = join(temporary, state.replaceAll(" ", "-"));
    mkdirSync(copy);
    writeFileSync(join(copy, "demo.mjs"), read(DEMO));
    if (state === "is not built") {
      mkdirSync(join(copy, "node_modules/.bin"), { recursive: true });
      writeFileSync(join(copy, "node_modules/.bin/dekto"), "");
    }
    const target = join(copy, "demo");
    const result = spawnSync(
      process.execPath,
      [join(copy, "demo.mjs"), "setup", "--dir", target],
      { encoding: "utf8" },
    );
    expect(result.status).toBe(1);
    expect(result.stderr).toBe(`demo: ${line}\n`);
    expect(existsSync(target)).toBe(false);
  });

  test("the private key is in no output of any run", () => {
    const pem = read(join(dir, "update.pem"));
    const body = pem
      .split("\n")
      .filter((line) => line !== "" && !line.startsWith("-----"))
      .join("");
    expect(body.length).toBeGreaterThan(40);
    // The 32-byte private scalar, in both base64 alphabets.
    const { d } = createPrivateKey(pem).export({ format: "jwk" });
    const scalar = [d, Buffer.from(d, "base64url").toString("base64")];
    expect(outputs.length).toBeGreaterThan(10);
    for (const output of outputs) {
      expect(output.replaceAll(/\s/g, "")).not.toContain(body);
      for (const text of scalar) expect(output).not.toContain(text);
    }
  });
});
