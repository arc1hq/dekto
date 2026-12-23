import { execFileSync } from "node:child_process";
import { hash } from "node:crypto";
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, onTestFinished, test } from "vitest";
import { dropRustFlags, packageRunner } from "./build-runner.mjs";

const VERSIONS = '{"runner":"0.4.0","protocol":54,"host_interface":4}\n';

/**
 * Packages a fake build with fake tools. Each tool is one function from the binary's text to
 * its new text, or to `null` if the tool fails.
 */
function packaged(tools) {
  const directory = mkdtempSync(join(tmpdir(), "dekto-test-"));
  onTestFinished(() => rmSync(directory, { recursive: true, force: true }));
  const executable = join(directory, "built");
  writeFileSync(executable, "symbols");
  mkdirSync(join(directory, "bin"));
  writeFileSync(join(directory, "bin/stale"), "");
  const calls = [];
  const run = (program, args) => {
    const binary = args.at(-1);
    if (args.includes("--version")) {
      expect(args).toEqual(["--version", "--json"]);
      expect(calls.at(-1)).toBe("verify");
      calls.push(`versions of ${readFileSync(program, "utf8")}`);
      return VERSIONS;
    }
    const tool =
      program === "strip" ? "strip" : args[0] === "-v" ? "verify" : "sign";
    calls.push(tool);
    const text = tools[tool](readFileSync(binary, "utf8"));
    if (text === null) throw new Error(`${tool} failed`);
    writeFileSync(binary, text);
    return "";
  };
  return {
    directory,
    calls,
    executable,
    package: () => packageRunner(executable, directory, run),
  };
}

const keep = (text) => text;
const fail = () => null;

const verifies = (text) => (text.includes("broken") ? null : text);

test.each([
  [
    "a stripped copy whose signature survives",
    { strip: () => "stripped", sign: fail, verify: verifies },
    ["strip", "verify", "versions of stripped"],
    "stripped",
    "stripped; its signature still verifies",
  ],
  [
    "a stripped copy that has to be signed again",
    {
      strip: () => "broken",
      sign: () => "stripped, signed",
      verify: verifies,
    },
    ["strip", "verify", "sign", "verify", "versions of stripped, signed"],
    "stripped, signed",
    "stripped and signed again, ad hoc",
  ],
  [
    "the build itself if signing the stripped copy fails",
    { strip: () => "broken", sign: fail, verify: verifies },
    ["strip", "verify", "sign", "verify", "versions of symbols"],
    "symbols",
    "not stripped: no stripped copy has a signature that verifies",
  ],
  [
    "the build itself if the new signature does not verify",
    { strip: () => "broken", sign: keep, verify: verifies },
    ["strip", "verify", "sign", "verify", "verify", "versions of symbols"],
    "symbols",
    "not stripped: no stripped copy has a signature that verifies",
  ],
  [
    "the build itself if strip fails",
    { strip: fail, sign: fail, verify: verifies },
    ["strip", "verify", "versions of symbols"],
    "symbols",
    "not stripped: no stripped copy has a signature that verifies",
  ],
])("packages %s", (_what, tools, calls, text, treatment) => {
  const run = packaged(tools);
  const manifest = {
    target: "darwin-arm64",
    protocol: 54,
    hostInterface: 4,
    version: "0.4.0",
    sha256: hash("sha256", text),
    bytes: text.length,
  };
  expect(run.package()).toEqual({ manifest, treatment });
  expect(run.calls).toEqual(calls);
  const bin = join(run.directory, "bin");
  expect(readdirSync(bin).sort()).toEqual(["dekto-runner", "runner.json"]);
  expect(readFileSync(join(bin, "dekto-runner"), "utf8")).toBe(text);
  expect(statSync(bin).mode & 0o777).toBe(0o755);
  expect(statSync(join(bin, "dekto-runner")).mode & 0o777).toBe(0o755);
  expect(JSON.parse(readFileSync(join(bin, "runner.json"), "utf8"))).toEqual(
    manifest,
  );
  // The build is left as it was, and nothing half-done stays behind.
  expect(readFileSync(run.executable, "utf8")).toBe("symbols");
  expect(readdirSync(run.directory).sort()).toEqual(["bin", "built"]);
});

test("a build that codesign refuses leaves the package as it was", () => {
  const run = packaged({ strip: keep, sign: keep, verify: fail });
  expect(run.package).toThrow(`codesign -v refuses ${run.executable} itself`);
  expect(readdirSync(run.directory).sort()).toEqual(["bin", "built"]);
  expect(readdirSync(join(run.directory, "bin"))).toEqual(["stale"]);
});

test("no variable replaces the repository's own compiler flags", () => {
  const environment = {
    RUSTFLAGS: "-C x",
    CARGO_ENCODED_RUSTFLAGS: "-Cx",
    CARGO_BUILD_RUSTFLAGS: "-C x",
    CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: "-C x",
    CARGO_TARGET_DIR: "/kept",
    MY_RUSTFLAGS: "kept",
  };
  dropRustFlags(environment);
  expect(environment).toEqual({
    CARGO_TARGET_DIR: "/kept",
    MY_RUSTFLAGS: "kept",
  });
});

test("plain Node loads the script, which vitest's own resolution would hide", () => {
  const script = new URL("./build-runner.mjs", import.meta.url).href;
  const load = `const { packageRunner } = await import(${JSON.stringify(script)}); console.log(typeof packageRunner);`;
  expect(
    execFileSync(process.execPath, ["--input-type=module", "-e", load], {
      encoding: "utf8",
    }),
  ).toBe("function\n");
});
