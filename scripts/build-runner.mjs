import { execFileSync } from "node:child_process";
import { hash } from "node:crypto";
import {
  chmodSync,
  copyFileSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  buildRunner,
  RunnerError,
  runCargo,
} from "../packages/dekto-cli/src/runner.ts";

// Fills packages/runner-darwin-arm64/bin from a release build: the binary, and the manifest
// the CLI checks it against before every start.

const PLATFORM = "darwin-arm64";

/**
 * Runs one program to its end and returns its stdout; throws if it fails.
 *
 * @typedef {(program: string, args: readonly string[]) => string} Run
 */

/** @type {Run} */
const run = (program, args) =>
  execFileSync(program, [...args], { encoding: "utf8", stdio: "pipe" });

/**
 * Copies `executable` and its manifest to `<directory>/bin`, replacing it in one step, and
 * returns the manifest and how the binary was stripped and signed. An arm64 Mac refuses to
 * run a binary whose signature is broken, so the stripped copy is kept only if its signature
 * verifies, if need be after an ad-hoc one was made.
 *
 * @param {string} executable
 * @param {string} directory
 * @param {Run} [runProgram]
 */
export function packageRunner(executable, directory, runProgram = run) {
  // A fresh file every time: macOS kills a process whose signed file is rewritten in place.
  const staging = mkdtempSync(join(directory, ".bin-"));
  try {
    const binary = join(staging, "dekto-runner");
    const copy = () => {
      rmSync(binary, { force: true });
      copyFileSync(executable, binary);
      chmodSync(binary, 0o755);
    };
    const succeeds = (program, args) => {
      try {
        runProgram(program, args);
        return true;
      } catch {
        return false;
      }
    };
    const verifies = () => succeeds("codesign", ["-v", binary]);
    const strip = () => {
      if (!succeeds("strip", [binary])) return null;
      if (verifies()) return "stripped; its signature still verifies";
      return succeeds("codesign", ["-f", "-s", "-", binary]) && verifies()
        ? "stripped and signed again, ad hoc"
        : null;
    };
    copy();
    let treatment = strip();
    if (treatment === null) {
      copy();
      if (!verifies())
        throw new RunnerError(`codesign -v refuses ${executable} itself`);
      treatment =
        "not stripped: no stripped copy has a signature that verifies";
    }
    const versions = JSON.parse(runProgram(binary, ["--version", "--json"]));
    const manifest = {
      target: PLATFORM,
      protocol: versions.protocol,
      hostInterface: versions.host_interface,
      version: versions.runner,
      sha256: hash("sha256", readFileSync(binary)),
      bytes: statSync(binary).size,
    };
    writeFileSync(
      join(staging, "runner.json"),
      `${JSON.stringify(manifest, null, 2)}\n`,
    );
    // mkdtemp's 0700 would keep other users out of an installed package.
    chmodSync(staging, 0o755);
    const bin = join(directory, "bin");
    rmSync(bin, { recursive: true, force: true });
    renameSync(staging, bin);
    return { manifest, treatment };
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

/**
 * Deletes every variable that would replace the flags in .cargo/config.toml (PF-5).
 *
 * @param {NodeJS.ProcessEnv} environment
 */
export function dropRustFlags(environment) {
  for (const name of Object.keys(environment))
    if (/^(?:CARGO_\w*)?RUSTFLAGS$/.test(name)) delete environment[name];
}

/** Builds and packages the runner of the repository this script is in. */
async function main() {
  const platform = `${process.platform}-${process.arch}`;
  if (platform !== PLATFORM)
    throw new RunnerError(
      `this machine is ${platform}; build the ${PLATFORM} runner on an Apple silicon Mac`,
    );
  dropRustFlags(process.env);
  const root = fileURLToPath(new URL("..", import.meta.url));
  const executable = await buildRunner(root, {
    runCargo,
    // After dropRustFlags, so the build says nothing of the flags it removed.
    cargoEnvironment: process.env,
    report: console.log,
  });
  const { manifest, treatment } = packageRunner(
    executable,
    join(root, "packages/runner-darwin-arm64"),
  );
  console.log(
    `${executable}: ${statSync(executable).size} bytes, packaged ${treatment}.`,
  );
  console.log(JSON.stringify(manifest, null, 2));
}

if (process.argv[1] === fileURLToPath(import.meta.url))
  try {
    await main();
  } catch (error) {
    if (!(error instanceof RunnerError)) throw error;
    console.error(`build-runner: ${error.message}`);
    process.exitCode = 1;
  }
