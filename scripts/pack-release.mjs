import { execFileSync } from "node:child_process";
import { hash } from "node:crypto";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { versionsOf } from "../packages/create-dekto/src/create.mjs";

// `pnpm pack:release`: builds the runner, packs the four npm packages into RELEASE_FOLDER
// (each package's prepack builds or checks what it ships), lists every packed file and
// checks it against what the package should hold. Publishes nothing. scripts/accept-dev.mjs
// installs these tarballs, as SHA256SUMS names them.

const ROOT = fileURLToPath(new URL("..", import.meta.url));
/** Where the tarballs go, git-ignored as every `dist/`. */
export const RELEASE_FOLDER = join(ROOT, "dist/npm");
/** The file of `<sha256>  <tarball>` lines that accept-dev checks before it installs. */
export const SUMS = "SHA256SUMS";

/** The packages in the order they are packed, and would be published: dependencies first. */
export const RELEASE_PACKAGES = [
  { directory: "runner-darwin-arm64", name: "dekto-runner-darwin-arm64" },
  { directory: "dekto", name: "@dekto/core" },
  { directory: "dekto-cli", name: "dekto-cli" },
  // Last: what it makes depends on the release's @dekto/core and dekto-cli.
  { directory: "create-dekto", name: "create-dekto" },
];
const RUNNER = "dekto-runner-darwin-arm64";

/** Every package holds these besides what SHAPES allows. */
const COMMON = ["package.json", "LICENSE", "README.md"];
const TEST_FILE =
  /(?:^|\/)[^/]*\.(?:test|test-helper|typecheck)\.(?:d\.)?[cm]?[jt]sx?$/;
const DEPENDENCY_FIELDS = [
  "dependencies",
  "devDependencies",
  "optionalDependencies",
  "peerDependencies",
];

/**
 * What each package may hold beyond COMMON, what it must hold, and which files are
 * executables.
 */
const SHAPES = {
  "@dekto/core": {
    allowed: /^dist\/[\w-]+\.(?:js|d\.ts)$/,
    required: ["dist/index.js", "dist/index.d.ts"],
    executables: [],
  },
  "dekto-cli": {
    allowed:
      /^(?:bin\/dekto\.mjs|dist\/main\.js|dist\/error-screen\/[\w-]+\.(?:tsx?|d\.ts)|dist\/build-settings\/(?:rust-toolchain\.toml|cargo-config\.toml|Cargo\.toml)|dist\/refresh-runtime\/(?:runtime\.js|LICENSE-react-refresh))$/,
    required: [
      "bin/dekto.mjs",
      "dist/main.js",
      "dist/error-screen/index.tsx",
      "dist/build-settings/rust-toolchain.toml",
      "dist/build-settings/cargo-config.toml",
      "dist/build-settings/Cargo.toml",
      "dist/refresh-runtime/runtime.js",
      "dist/refresh-runtime/LICENSE-react-refresh",
    ],
    executables: ["bin/dekto.mjs"],
  },
  "create-dekto": {
    allowed:
      /^(?:bin\/create-dekto\.cjs|src\/create\.mjs|template\/(?:gitignore|tsconfig\.json|src\/index\.tsx))$/,
    required: [
      "bin/create-dekto.cjs",
      "src/create.mjs",
      "template/gitignore",
      "template/tsconfig.json",
      "template/src/index.tsx",
    ],
    executables: ["bin/create-dekto.cjs"],
  },
  [RUNNER]: {
    // The notices of what the runner links, which `dekto package` copies into every app.
    allowed:
      /^(?:bin\/dekto-runner|bin\/runner\.json|THIRD-PARTY-NOTICES\.txt)$/,
    required: [
      "bin/dekto-runner",
      "bin/runner.json",
      "THIRD-PARTY-NOTICES.txt",
    ],
    executables: ["bin/dekto-runner"],
  },
};

/**
 * @typedef {{ path: string, mode: number, bytes: Buffer }} PackedFile
 *   A file of a tarball, `path` relative to its `package/` folder.
 * @typedef {{ version: string, license: Buffer, forbidden: readonly string[] }} Expected
 *   The release's version, the repository's LICENSE, and texts no file may hold (this
 *   machine's paths).
 */

/** The paths `exports` and `types` name, `./` dropped. */
function exportedPaths(manifest) {
  const found = [];
  const visit = (value) => {
    if (typeof value === "string") found.push(value.replace(/^\.\//, ""));
    else if (typeof value === "object" && value !== null)
      for (const entry of Object.values(value)) visit(entry);
  };
  visit(manifest.exports);
  visit(manifest.types);
  return new Set(found);
}

/**
 * What is wrong with the packed package `name`, one line each; empty when nothing is.
 *
 * @param {string} name
 * @param {readonly PackedFile[]} files
 * @param {Expected} expected
 * @returns {string[]}
 */
export function packedProblems(name, files, { version, license, forbidden }) {
  const problems = [];
  const shape = SHAPES[name];
  if (shape === undefined) return [`${name} is not a package of this release`];
  const byPath = new Map(files.map((file) => [file.path, file]));
  for (const path of [...COMMON, ...shape.required])
    if (!byPath.has(path)) problems.push(`${path} is missing`);
  const packedLicense = byPath.get("LICENSE");
  if (packedLicense !== undefined && !packedLicense.bytes.equals(license))
    problems.push("LICENSE is not the repository's LICENSE");
  for (const { path, mode, bytes } of files) {
    if (TEST_FILE.test(path)) problems.push(`${path} is a test file`);
    else if (!COMMON.includes(path) && !shape.allowed.test(path))
      problems.push(`${path} is not a file this package ships`);
    const executable = (mode & 0o111) !== 0;
    if (shape.executables.includes(path) !== executable)
      problems.push(
        `${path} is ${executable ? "" : "not "}executable (mode ${(mode & 0o777).toString(8)})`,
      );
    for (const text of forbidden)
      if (bytes.includes(text))
        problems.push(
          `${path} holds ${text}, a path of the machine that packed it`,
        );
    if (path.endsWith(".map")) {
      const { sources = [] } = JSON.parse(bytes.toString("utf8"));
      for (const source of sources)
        if (source.startsWith("/") || /^[a-z]+:/i.test(source))
          problems.push(
            `${path} names the source ${source} by an absolute path`,
          );
    }
  }
  const manifestFile = byPath.get("package.json");
  if (manifestFile === undefined) return problems;
  const manifest = JSON.parse(manifestFile.bytes.toString("utf8"));
  if (manifest.name !== name)
    problems.push(`package.json names ${manifest.name}, not ${name}`);
  if (manifest.version !== version)
    problems.push(
      `package.json says ${manifest.version}, the release is ${version}`,
    );
  for (const field of DEPENDENCY_FIELDS)
    for (const [dependency, range] of Object.entries(manifest[field] ?? {}))
      if (range.startsWith("workspace:"))
        problems.push(
          `package.json ${field}.${dependency} is ${range}, which no registry resolves`,
        );
  for (const path of exportedPaths(manifest))
    if (!byPath.has(path))
      problems.push(`package.json exports ${path}, which is not packed`);
  if (
    name === "dekto-cli" &&
    manifest.optionalDependencies?.[RUNNER] !== version
  )
    problems.push(
      `package.json optionalDependencies.${RUNNER} is ${manifest.optionalDependencies?.[RUNNER]}, not exactly ${version}`,
    );
  if (name === "create-dekto") {
    // It runs as it is, with Node alone; its devDependencies name the versions it writes.
    for (const field of DEPENDENCY_FIELDS.filter(
      (field) => field !== "devDependencies",
    ))
      if (Object.keys(manifest[field] ?? {}).length > 0)
        problems.push(
          `package.json has ${field}, and create-dekto runs without any`,
        );
    try {
      versionsOf(manifest);
    } catch (error) {
      problems.push(error.message);
    }
  }
  const runnerManifest =
    name === RUNNER ? byPath.get("bin/runner.json") : undefined;
  if (runnerManifest !== undefined) {
    const runner = JSON.parse(runnerManifest.bytes.toString("utf8"));
    if (runner.version !== version)
      problems.push(
        `bin/runner.json says ${runner.version}, the release is ${version}`,
      );
  }
  return problems;
}

/** Every regular file under `directory`, relative to it. */
function walk(directory, under = directory) {
  return readdirSync(under, { withFileTypes: true }).flatMap((entry) => {
    const path = join(under, entry.name);
    if (entry.isDirectory()) return walk(directory, path);
    return [
      {
        path: relative(directory, path),
        mode: lstatSync(path).mode,
        bytes: readFileSync(path),
      },
    ];
  });
}

/** The files of `tarball`, as `tar` writes them out. */
function unpack(tarball) {
  const folder = mkdtempSync(join(tmpdir(), "dekto-pack-release-"));
  try {
    execFileSync("tar", ["-xzf", tarball, "-C", folder]);
    return walk(join(folder, "package"));
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** The file `pnpm pack` writes: a scoped `@scope/name` packs as `scope-name`. */
function tarballName(name, version) {
  return `${name.replace(/^@/, "").replace("/", "-")}-${version}.tgz`;
}

/**
 * Packs one package into RELEASE_FOLDER; its prepack builds or refuses first. Returns the
 * tarball, or `null` after printing why pnpm packed nothing.
 */
function pack({ directory, name }, version) {
  try {
    // pnpm lists the packed files on stdout, where a prepack's tools (tsc) say what failed.
    execFileSync("pnpm", ["pack", "--pack-destination", RELEASE_FOLDER], {
      cwd: join(ROOT, "packages", directory),
      encoding: "utf8",
      stdio: ["ignore", "pipe", "inherit"],
    });
  } catch (error) {
    process.stderr.write(error.stdout ?? "");
    console.error(`  FAIL ${name}: pnpm pack ended with ${error.status}`);
    return null;
  }
  const tarball = join(RELEASE_FOLDER, tarballName(name, version));
  if (existsSync(tarball)) return tarball;
  console.error(`  FAIL ${name}: pnpm pack wrote no ${tarball}`);
  return null;
}

function main() {
  const { version } = JSON.parse(
    readFileSync(join(ROOT, "packages/dekto/package.json"), "utf8"),
  );
  execFileSync(process.execPath, [join(ROOT, "scripts/build-runner.mjs")], {
    cwd: ROOT,
    stdio: "inherit",
  });
  rmSync(RELEASE_FOLDER, { recursive: true, force: true });
  mkdirSync(RELEASE_FOLDER, { recursive: true });
  // The checkout, the home folder and a target folder elsewhere are this machine's.
  const forbidden = [ROOT.replace(/\/$/, ""), homedir()];
  if (process.env.CARGO_TARGET_DIR)
    forbidden.push(process.env.CARGO_TARGET_DIR);
  const license = readFileSync(join(ROOT, "LICENSE"));
  const expected = { version, license, forbidden };
  const sums = [];
  let failed = 0;
  for (const release of RELEASE_PACKAGES) {
    const tarball = pack(release, version);
    if (tarball === null) {
      failed++;
      continue;
    }
    const bytes = readFileSync(tarball);
    const sha256 = hash("sha256", bytes);
    const file = relative(RELEASE_FOLDER, tarball);
    sums.push(`${sha256}  ${file}`);
    console.log(`\n${file}  ${bytes.length} bytes  sha256 ${sha256}`);
    const files = unpack(tarball).sort((a, b) => a.path.localeCompare(b.path));
    for (const { path, mode, bytes: contents } of files)
      console.log(
        `  ${(mode & 0o777).toString(8)} ${String(contents.length).padStart(9)}  ${path}`,
      );
    const problems = packedProblems(release.name, files, expected);
    for (const problem of problems)
      console.error(`  FAIL ${release.name}: ${problem}`);
    console.log(
      `  ${files.length} files${problems.length === 0 ? ", as expected" : `, ${problems.length} problems`}`,
    );
    failed += problems.length;
  }
  writeFileSync(join(RELEASE_FOLDER, SUMS), `${sums.join("\n")}\n`);
  console.log(
    `\n${relative(ROOT, join(RELEASE_FOLDER, SUMS))}:\n${sums.join("\n")}`,
  );
  if (failed > 0) {
    console.error(
      `pack:release: ${failed} problems; nothing here may be published`,
    );
    process.exitCode = 1;
  } else
    console.log(
      `pack:release: ${RELEASE_PACKAGES.length} packages, ${version}`,
    );
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
