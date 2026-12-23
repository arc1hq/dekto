import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import {
  checkAgentsLayout,
  checkCrateBoundaries,
  checkDuplicateHelpers,
  checkFileSizes,
  checkFixtureVersions,
  checkFsDependencies,
  checkGpuiFreeModules,
  checkHeadingStageIds,
  checkLineCitations,
  checkLinks,
  checkModuleDependencies,
  checkNetDependencies,
  checkNodeTables,
  checkProtocolVersion,
  checkReleaseVersions,
  checkStageIdsResolve,
  checkStorageDependencies,
  checkTestCrateRoots,
  checkTestHooks,
  checkThreadDependencies,
  countStageTags,
  DUPLICATES_FAIL,
  FILE_SIZE_LIMIT,
  FIXTURE_VERSIONS,
  GPUI_FREE_MODULES,
  lexRust,
  lineCount,
  runChecks,
  slug,
} from "./check-repo.mjs";

// IDs that resolve nowhere, assembled at run time so this file never cites them
// itself: check-repo searches every code file for stage IDs.
const UNKNOWN = ["ZZ", "9"].join("-");
const OTHER = ["QQ", "1"].join("-");
const GONE = ["NO", "SUCH"].join("-");

// The smallest tree every check accepts; each test changes one file of it.
const GOOD = {
  "AGENTS.md": [
    "# Rules",
    "",
    "## Layout",
    "",
    "```",
    "crates/dekto-core     core",
    "crates/dekto-gpui     the only crate that names gpui",
    "crates/dekto-js       the only crate that names rquickjs",
    "crates/dekto-module   no engine, GPUI or dekto-core dependency",
    "crates/dekto-storage  no UI, JS or HTTP dependency",
    "crates/dekto-net      no UI or JS dependency",
    "crates/dekto-fs       std and rustix only",
    "crates/dekto-thread   std only",
    "docs/decisions/       decision records",
    "docs/protocol.md      the contract",
    "```",
    "",
  ].join("\n"),
  "crates/dekto-core/Cargo.toml":
    '[package]\nname = "dekto-core"\n\n[dependencies]\nserde.workspace = true\n',
  "crates/dekto-core/src/lib.rs":
    "//! The core (CUA-4).\npub const PROTOCOL_VERSION: u32 = 3;\n",
  "crates/dekto-core/tests/tree.rs": "#![cfg(test)]\n#[test]\nfn builds() {}\n",
  "crates/dekto-gpui/Cargo.toml":
    '[package]\nname = "dekto-gpui"\n\n[dependencies]\ngpui.workspace = true\n',
  "crates/dekto-gpui/src/lib.rs": "use gpui::Window;\n",
  ...Object.fromEntries(
    GPUI_FREE_MODULES.map((module) => [
      `${module}.rs`,
      "use dekto_core::NodeId;\n",
    ]),
  ),
  "crates/dekto-js/Cargo.toml":
    '[package]\nname = "dekto-js"\n\n[dependencies]\nrquickjs.workspace = true\n',
  "crates/dekto-js/src/lib.rs": "use rquickjs::Runtime;\n",
  "crates/dekto-module/Cargo.toml":
    '[package]\nname = "dekto-module"\n\n[dependencies]\nthiserror.workspace = true\n',
  "crates/dekto-storage/Cargo.toml":
    '[package]\nname = "dekto-storage"\n\n[dependencies]\nthiserror.workspace = true\n',
  "crates/dekto-net/Cargo.toml":
    '[package]\nname = "dekto-net"\n\n[dependencies]\nureq.workspace = true\n',
  "crates/dekto-fs/Cargo.toml":
    '[package]\nname = "dekto-fs"\n\n[dependencies]\nthiserror.workspace = true\n',
  "crates/dekto-thread/Cargo.toml":
    '[package]\nname = "dekto-thread"\n\n[lints]\nworkspace = true\n',
  "docs/decisions/CUA-4.md": "# CUA-4: a decision\n\n## Context\n\nWhy.\n",
  "docs/protocol.md": [
    "# Dekto protocol version 3",
    "",
    "See [Versions](#versions) and [the ADR](decisions/CUA-4.md#context).",
    "",
    "## Versions",
    "",
    "| version | adds |",
    "| ------- | ---- |",
    "| 2       | a    |",
    "| 3       | b    |",
    "",
  ].join("\n"),
  ...Object.fromEntries(
    Object.entries(FIXTURE_VERSIONS).map(([path, count]) => [
      path,
      JSON.stringify({ steps: Array(count).fill({ batch: { version: 1 } }) }),
    ]),
  ),
  "Cargo.toml":
    '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nversion = "1.2.3"\nedition = "2024"\n',
  "Cargo.lock": lockOf("1.2.3"),
  "examples/native/native/Cargo.lock": lockOf("1.2.3"),
  "packages/dekto/package.json":
    '{ "name": "@dekto/core", "version": "1.2.3" }\n',
  "packages/dekto-cli/package.json":
    '{ "name": "dekto-cli", "version": "1.2.3" }\n',
  "packages/runner-darwin-arm64/package.json":
    '{ "name": "dekto-runner-darwin-arm64", "version": "1.2.3" }\n',
  "packages/create-dekto/package.json":
    '{ "name": "create-dekto", "version": "1.2.3" }\n',
  "packages/dekto/src/host-config.ts": '    rendererVersion: "1.2.3",\n',
};

/** A Cargo.lock with dekto-core at `version` and a registry crate of the same name scheme. */
function lockOf(version) {
  return [
    "version = 4",
    "",
    "[[package]]",
    'name = "dekto-core"',
    `version = "${version}"`,
    'dependencies = ["serde"]',
    "",
    "[[package]]",
    'name = "dekto-other"',
    'version = "9.9.9"',
    'source = "registry+https://github.com/rust-lang/crates.io-index"',
    "",
  ].join("\n");
}

const ALLOW = {
  fileSize: {},
  duplicates: [],
  notStageIds: ["UTF-8"],
  layoutPending: [],
  gpuiTestHooks: { cfgTest: 0, testCount: 0 },
};

function repoOf(files) {
  return {
    paths: Object.keys(files).sort(),
    read(path) {
      const text = files[path];
      if (text === undefined) throw new Error(`test repo has no ${path}`);
      return text;
    },
  };
}

function withFiles(changes) {
  return repoOf({ ...GOOD, ...changes });
}

function lines(count) {
  return "x\n".repeat(count);
}

describe("the good tree", () => {
  it("passes every check", () => {
    for (const result of runChecks(repoOf(GOOD), ALLOW)) {
      expect(result.errors, result.name).toEqual([]);
    }
  });

  it("fails every check that has nothing to examine", () => {
    const empty = repoOf({});
    const failing = runChecks(empty, ALLOW)
      .filter((result) => result.errors.length > 0)
      .map((result) => result.name);
    expect(failing).toEqual([
      "protocol version",
      "line citations",
      "links",
      "stage IDs resolve",
      "AGENTS.md layout",
      "crate boundaries",
      "GPUI-free list modules",
      "dekto-module dependencies",
      "dekto-storage dependencies",
      "dekto-net dependencies",
      "dekto-fs dependencies",
      "dekto-thread dependencies",
      "file sizes",
      "dekto-gpui test hooks",
      "dekto-gpui node tables",
      "test crate roots",
      "fixture versions",
      "duplicate test helpers",
      "release versions",
    ]);
  });
});

describe("protocol version", () => {
  it("fails when the title names another version", () => {
    const doc = GOOD["docs/protocol.md"].replace("version 3", "version 2");
    expect(
      checkProtocolVersion(withFiles({ "docs/protocol.md": doc })).errors,
    ).toEqual([
      'docs/protocol.md:1: the title must be "# Dekto protocol version 3" (PROTOCOL_VERSION in crates/dekto-core/src/lib.rs)',
    ]);
  });

  it("fails when the version table lacks the current row", () => {
    const doc = GOOD["docs/protocol.md"].replace("| 3       | b    |\n", "");
    expect(
      checkProtocolVersion(withFiles({ "docs/protocol.md": doc })).errors,
    ).toEqual([
      "docs/protocol.md:9: the version table ends at 2; add the row for PROTOCOL_VERSION 3",
    ]);
  });

  it("fails when a table row is skipped", () => {
    const doc = GOOD["docs/protocol.md"].replace("| 2 ", "| 1 ");
    expect(
      checkProtocolVersion(withFiles({ "docs/protocol.md": doc })).errors,
    ).toEqual([
      "docs/protocol.md:10: version table row 3 follows 1; rows must count up by one",
    ]);
  });

  it("fails when the constant or the table cannot be found", () => {
    const noConstant = withFiles({
      "crates/dekto-core/src/lib.rs": "//! The core (CUA-4).\n",
    });
    expect(checkProtocolVersion(noConstant).errors[0]).toMatch(
      /^crates\/dekto-core\/src\/lib\.rs: no `pub const PROTOCOL_VERSION/,
    );
    const noTable = withFiles({
      "docs/protocol.md": "# Dekto protocol version 3\n",
    });
    expect(checkProtocolVersion(noTable).errors).toEqual([
      'docs/protocol.md: no "## Versions" table with one "| N | ..." row per version',
    ]);
  });
});

describe("line citations", () => {
  it("fails on a Dekto file cited by line, with or without crates/", () => {
    const repo = withFiles({
      "docs/notes.md":
        "See crates/dekto-gpui/src/retained/paint.rs:120.\nAnd `dekto-core/src/tree.rs:9`.\n",
    });
    expect(checkLineCitations(repo).errors).toEqual([
      "docs/notes.md:1: crates/dekto-gpui/src/retained/paint.rs:120 cites Dekto code by line number; cite the symbol (`crate::module::Item`) instead",
      "docs/notes.md:2: dekto-core/src/tree.rs:9 cites Dekto code by line number; cite the symbol (`crate::module::Item`) instead",
    ]);
  });

  it("allows pinned Zed and registry citations and Dekto files without a line", () => {
    const repo = withFiles({
      "docs/notes.md":
        "crates/gpui/src/window.rs:4461, accesskit-0.24.1/src/lib.rs:10, crates/dekto-core/src/tree.rs\n",
    });
    expect(checkLineCitations(repo).errors).toEqual([]);
  });

  it("fails on TypeScript sources cited by line", () => {
    const repo = withFiles({
      "README.md": "packages/dekto/src/op-emitter.ts:300\n",
    });
    expect(checkLineCitations(repo).errors).toHaveLength(1);
  });

  it("fails on test bench sources cited by line", () => {
    const repo = withFiles({
      "docs/notes.md":
        "testbench/src/cards/list.tsx:40 and testbench/echo-server.mjs:7\n",
    });
    expect(checkLineCitations(repo).errors).toHaveLength(2);
  });
});

describe("heading stage IDs", () => {
  it("fails on a stage ID in a heading", () => {
    const repo = withFiles({
      "docs/notes.md": "# Notes\n\n## Toolbar (TB-0)\n",
    });
    expect(checkHeadingStageIds(repo, ALLOW).errors).toEqual([
      "docs/notes.md:3: heading names stage ID TB-0; describe the topic and move the ID into the text (or an ADR in docs/decisions/)",
    ]);
  });

  it("allows an ADR title naming its own ID, look-alikes and fenced lines", () => {
    const repo = withFiles({
      "docs/notes.md": "## UTF-8 offsets\n\n```\n# TB-0 in a fence\n```\n",
    });
    expect(checkHeadingStageIds(repo, ALLOW).errors).toEqual([]);
  });

  it("fails on an ADR's own ID below its title or another ID in its title", () => {
    const repo = withFiles({
      "docs/decisions/CUA-4.md": "# CUA-4: after TB-0\n\n## CUA-4 again\n",
    });
    expect(
      checkHeadingStageIds(repo, ALLOW).errors.map((error) =>
        error.split(":", 2).join(":"),
      ),
    ).toEqual(["docs/decisions/CUA-4.md:1", "docs/decisions/CUA-4.md:3"]);
  });
});

describe("links", () => {
  it("fails on a missing file", () => {
    const repo = withFiles({ "docs/notes.md": "[gone](gone.md)\n" });
    expect(checkLinks(repo).errors).toEqual([
      "docs/notes.md:1: link gone.md points at docs/gone.md, which does not exist",
    ]);
  });

  it("fails on a missing anchor", () => {
    const repo = withFiles({
      "docs/notes.md": "[x](protocol.md#nowhere)\n",
    });
    expect(checkLinks(repo).errors).toEqual([
      "docs/notes.md:1: link protocol.md#nowhere: docs/protocol.md has no heading with anchor #nowhere",
    ]);
  });

  it("fails on an anchor into a non-Markdown file and on a link out of the repo", () => {
    const repo = withFiles({
      "docs/notes.md":
        "[a](../crates/dekto-core/src/lib.rs#L2) [b](../../outside.md)\n",
    });
    expect(checkLinks(repo).errors).toEqual([
      "docs/notes.md:1: link ../crates/dekto-core/src/lib.rs#L2 has an anchor into a non-Markdown file; cite a symbol instead",
      "docs/notes.md:1: link ../../outside.md points at ../outside.md, which does not exist",
    ]);
  });

  it("follows GitHub slugs, duplicate suffixes, directories and reference links", () => {
    const repo = withFiles({
      "docs/notes.md": [
        "## The `selected_style` merge",
        "## Repeat",
        "## Repeat",
        "[a](#the-selected_style-merge) [b](#repeat-1) [c](decisions/) [d](https://example.com/x#y)",
        "[ref]: protocol.md#versions",
        "```",
        "[ignored](nowhere.md)",
        "```",
        "",
      ].join("\n"),
    });
    expect(checkLinks(repo).errors).toEqual([]);
  });

  it("matches GitHub's heading slug rules", () => {
    expect(slug("`Select` on a selected cell: v49!")).toBe(
      "select-on-a-selected-cell-v49",
    );
  });
});

describe("stage IDs resolve", () => {
  it("fails on an ID cited in code and explained nowhere under docs/", () => {
    const repo = withFiles({
      "crates/dekto-core/src/tree.rs": `fn a() {}\n// See ${UNKNOWN}.\n`,
    });
    expect(checkStageIdsResolve(repo, ALLOW).errors).toEqual([
      `crates/dekto-core/src/tree.rs:2: stage ID ${UNKNOWN} is cited in code but explained nowhere under docs/; add it to its component doc or the glossary in docs/decisions/README.md, or drop the citation`,
    ]);
  });

  it("searches TOML comments and string literals too", () => {
    const repo = withFiles({
      "Cargo.toml": `[workspace]\nmembers = ["a"] # ${OTHER} note\n`,
      "packages/dekto/src/a.test.ts": `import { test } from "vitest";\n\ntest("bezel (${UNKNOWN})", () => {});\n`,
    });
    expect(
      checkStageIdsResolve(repo, ALLOW).errors.map(
        (error) => error.split(": ", 1)[0],
      ),
    ).toEqual(["Cargo.toml:2", "packages/dekto/src/a.test.ts:3"]);
  });

  it("notes look-alike entries that no longer occur", () => {
    const allow = { ...ALLOW, notStageIds: ["UTF-8", GONE] };
    const result = checkStageIdsResolve(repoOf(GOOD), allow);
    expect(result.errors).toEqual([]);
    expect(result.notices).toEqual([
      "scripts/check-repo.allow.json: notStageIds entry UTF-8 no longer occurs in code; remove it",
      `scripts/check-repo.allow.json: notStageIds entry ${GONE} no longer occurs in code; remove it`,
    ]);
  });
});

describe("AGENTS.md layout", () => {
  it("fails on a crate or docs entry the layout does not name", () => {
    const repo = withFiles({
      "crates/dekto-list/Cargo.toml": "[package]\n",
      "docs/host.md": "# Host\n",
    });
    expect(checkAgentsLayout(repo, ALLOW).errors).toEqual([
      "AGENTS.md: the Layout block must name crates/dekto-list; add a line for it",
      "AGENTS.md: the Layout block must name docs/host.md; add a line for it",
    ]);
  });

  it("only notes pending entries, and notes stale ones", () => {
    const repo = withFiles({ "crates/dekto-list/Cargo.toml": "[package]\n" });
    const result = checkAgentsLayout(repo, {
      ...ALLOW,
      layoutPending: ["crates/dekto-list", "docs/decisions/"],
    });
    expect(result.errors).toEqual([]);
    expect(result.notices).toEqual([
      "AGENTS.md: Layout does not name crates/dekto-list yet (pending in scripts/check-repo.allow.json)",
      "scripts/check-repo.allow.json: layoutPending entry docs/decisions is now in AGENTS.md; remove it",
    ]);
  });

  it("fails when the Layout block is gone", () => {
    const repo = withFiles({ "AGENTS.md": "# Rules\n" });
    expect(checkAgentsLayout(repo, ALLOW).errors).toEqual([
      'AGENTS.md: no "## Layout" heading followed by a fenced block',
    ]);
  });
});

describe("crate boundaries", () => {
  it("fails when another manifest names gpui, even renamed or as a feature", () => {
    const repo = withFiles({
      "crates/dekto-core/Cargo.toml":
        '[dependencies]\nui = { package = "gpui", version = "1" }\n\n[features]\nx = ["gpui_platform/test-support"]\n',
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([
      "crates/dekto-core/Cargo.toml:2: gpui names GPUI outside crates/dekto-gpui (AGENTS.md invariant 4); route it through crates/dekto-gpui",
      "crates/dekto-core/Cargo.toml:5: gpui_platform names GPUI outside crates/dekto-gpui (AGENTS.md invariant 4); route it through crates/dekto-gpui",
    ]);
  });

  it("fails on rquickjs paths outside dekto-js and gpui paths outside dekto-gpui", () => {
    const repo = withFiles({
      "crates/dekto-gpui/src/js.rs": "fn f(_: rquickjs::Value) {}\n",
      "crates/dekto-runner/Cargo.toml": '[dependencies]\nrquickjs = "0.14"\n',
      "crates/dekto-runner/src/main.rs":
        "extern crate gpui;\nfn main() { gpui::run(); }\n",
    });
    expect(
      checkCrateBoundaries(repo).errors.map((error) =>
        error.slice(0, error.indexOf(" names ")),
      ),
    ).toEqual([
      "crates/dekto-gpui/src/js.rs:1: rquickjs::",
      "crates/dekto-runner/Cargo.toml:2: rquickjs",
      "crates/dekto-runner/src/main.rs:1: extern crate gpui",
      "crates/dekto-runner/src/main.rs:2: gpui::",
    ]);
  });

  it("allows dekto-gpui by name, dekto_gpui paths and manifest comments", () => {
    const repo = withFiles({
      "crates/dekto-runner/Cargo.toml":
        '[dependencies]\ndekto-gpui = { path = "../dekto-gpui" } # wraps gpui\n',
      "crates/dekto-runner/src/main.rs": "fn main() { dekto_gpui::run(); }\n",
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([]);
  });

  it("keeps the rquickjs message", () => {
    const repo = withFiles({
      "crates/dekto-core/src/lib.rs": "use rquickjs::Value;\n",
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([
      "crates/dekto-core/src/lib.rs:1: use rquickjs names the JS engine outside crates/dekto-js (AGENTS.md invariant 5); route it through crates/dekto-js",
    ]);
  });

  it("fails when another manifest names an HTTP or TLS crate, even renamed or as a feature", () => {
    const repo = withFiles({
      "crates/dekto-core/Cargo.toml": [
        "[dependencies]",
        'rustls = "0.23"',
        'tls = { package = "rustls" }',
        'pki = { package = "rustls_pki_types" }',
        'ring = "0.17"',
        "",
        "[features]",
        'x = ["ureq/json", "dep:webpki-roots"]',
        "",
      ].join("\n"),
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([
      "crates/dekto-core/Cargo.toml:2: rustls names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
      "crates/dekto-core/Cargo.toml:3: rustls names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
      "crates/dekto-core/Cargo.toml:4: rustls_pki_types names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
      "crates/dekto-core/Cargo.toml:5: ring names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
      "crates/dekto-core/Cargo.toml:8: ureq names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
      "crates/dekto-core/Cargo.toml:8: webpki-roots names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
    ]);
  });

  it("fails on each HTTP or TLS crate of the HTTPS stack in another manifest", () => {
    const names = [
      "ureq",
      "ureq-proto",
      "rustls",
      "rustls-pki-types",
      "rustls-webpki",
      "webpki-roots",
      "httparse",
      "ring",
    ];
    const repo = withFiles({
      "crates/dekto-runner/Cargo.toml": `[dependencies]\n${names.map((name) => `${name} = "1"`).join("\n")}\n`,
    });
    expect(
      checkCrateBoundaries(repo).errors.map((error) =>
        error.slice(0, error.indexOf(" names ")),
      ),
    ).toEqual(
      names.map(
        (name, index) => `crates/dekto-runner/Cargo.toml:${index + 2}: ${name}`,
      ),
    );
  });

  it("fails on HTTP or TLS crate paths outside dekto-updates", () => {
    const repo = withFiles({
      "crates/dekto-runner/src/main.rs": [
        "use webpki_roots::TLS_SERVER_ROOTS;",
        "fn main() { let _ = rustls::ClientConfig::builder(); }",
        "fn get() { ureq_proto::Request::new(); }",
        "extern crate httparse;",
        "fn roots() { dekto_updates::rustls_pki_types::Der::new(); }",
        "",
      ].join("\n"),
    });
    expect(
      checkCrateBoundaries(repo).errors.map((error) =>
        error.slice(0, error.indexOf(" names ")),
      ),
    ).toEqual([
      "crates/dekto-runner/src/main.rs:1: use webpki_roots",
      "crates/dekto-runner/src/main.rs:2: rustls::",
      "crates/dekto-runner/src/main.rs:3: ureq_proto::",
      "crates/dekto-runner/src/main.rs:4: extern crate httparse",
      "crates/dekto-runner/src/main.rs:5: rustls_pki_types::",
    ]);
  });

  it("allows HTTP and TLS crates inside dekto-updates and feature forwards to it", () => {
    const repo = withFiles({
      "crates/dekto-updates/Cargo.toml":
        '[dependencies]\nureq = "3"\nrustls = { version = "0.23", features = ["ring"] }\nwebpki-roots = "1"\n',
      "crates/dekto-updates/src/https.rs":
        'use webpki_roots::TLS_SERVER_ROOTS;\nfn f() { rustls::crypto::ring::default_provider(); ureq::get(""); }\n',
      "crates/dekto-runner/Cargo.toml":
        '[dependencies]\ndekto-updates = { path = "../dekto-updates" } # wraps ureq\n\n[features]\nx = ["dekto-updates/test-support"]\n',
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([]);
  });

  it("allows HTTP and TLS crates inside dekto-net and still fails on them in dekto-runner", () => {
    const repo = withFiles({
      "crates/dekto-net/Cargo.toml":
        "[dependencies]\nureq.workspace = true\nrustls.workspace = true\n",
      "crates/dekto-net/src/agent.rs":
        "use ureq::tls::RootCerts;\nfn f() { rustls::crypto::ring::default_provider(); }\n",
      "crates/dekto-runner/src/net.rs": 'fn get() { ureq::get(""); }\n',
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([
      "crates/dekto-runner/src/net.rs:1: ureq:: names an HTTP or TLS crate outside crates/dekto-updates and crates/dekto-net (AGENTS.md Layout); route it through crates/dekto-updates or crates/dekto-net",
    ]);
  });

  it("still fails on GPUI and the JS engine inside dekto-net", () => {
    const repo = withFiles({
      "crates/dekto-net/src/lib.rs":
        "use gpui::App;\nfn f(_: rquickjs::Value) {}\n",
    });
    expect(
      checkCrateBoundaries(repo).errors.map((error) =>
        error.slice(0, error.indexOf(" names ")),
      ),
    ).toEqual([
      "crates/dekto-net/src/lib.rs:1: use gpui",
      "crates/dekto-net/src/lib.rs:2: rquickjs::",
    ]);
  });

  it("allows names that only contain an HTTP or TLS crate and the word ring in Rust", () => {
    const repo = withFiles({
      "crates/dekto-runner/Cargo.toml":
        '[dependencies]\nnot-rustls-x = "1"\nmyureq = "1"\nfocus_ring = "1"\nringbuf = "1"\n',
      "crates/dekto-gpui/src/focus.rs": [
        "mod ring;",
        "use my_rustls::Config;",
        "fn f(ring: Hsla) { ring::paint(ring); notureq::get(); String::new(); }",
        "",
      ].join("\n"),
    });
    expect(checkCrateBoundaries(repo).errors).toEqual([]);
  });
});

describe("dekto-module dependencies", () => {
  const manifest = "crates/dekto-module/Cargo.toml";
  const head = '[package]\nname = "dekto-module"\n\n';

  it("fails on dekto-core, dekto-gpui or dekto-js in any dependency table, however named", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "dekto-core.workspace = true",
        'core = { package = "dekto-core", version = "0.1" }',
        "[dev-dependencies]",
        'dekto-gpui = { path = "../dekto-gpui", features = ["test-support"] }',
        "[build-dependencies]",
        'engine = { path = "../dekto-js" }',
        "[features]",
        'serde = ["dekto_core/serde"]',
        "",
      ].join("\n"),
    });
    expect(
      checkModuleDependencies(repo).errors.map((error) =>
        error.slice(0, error.indexOf(" is a ")),
      ),
    ).toEqual([
      `${manifest}:6: dekto-core`,
      `${manifest}:7: dekto-core`,
      `${manifest}:9: dekto-gpui`,
      `${manifest}:9: dekto-gpui`,
      `${manifest}:11: dekto-js`,
      `${manifest}:13: dekto_core`,
    ]);
  });

  it("fails on gpui and rquickjs too, and says why", () => {
    const repo = withFiles({
      [manifest]: `${head}[dev-dependencies]\ngpui_platform.workspace = true\nrquickjs = "0.11"\n`,
    });
    expect(checkModuleDependencies(repo).errors).toEqual([
      `${manifest}:5: gpui_platform is a dependency dekto-module must not have (AGENTS.md Layout: no engine, GPUI or dekto-core dependency); an app's runner crate builds its modules against dekto-module alone`,
      `${manifest}:6: rquickjs is a dependency dekto-module must not have (AGENTS.md Layout: no engine, GPUI or dekto-core dependency); an app's runner crate builds its modules against dekto-module alone`,
    ]);
  });

  it("allows other crates, comments and the crate's own name", () => {
    const repo = withFiles({
      [manifest]: `${head}[dependencies]\nthiserror.workspace = true # unlike dekto-core\ndekto-modules-extra = "1"\nmy-dekto-js = "1"\n`,
      "crates/dekto-runner/Cargo.toml":
        '[dependencies]\ndekto-core = { path = "../dekto-core" }\n',
    });
    expect(checkModuleDependencies(repo).errors).toEqual([]);
  });

  it("fails when the manifest is gone", () => {
    const files = { ...GOOD };
    delete files[manifest];
    expect(checkModuleDependencies(repoOf(files)).errors).toEqual([
      `${manifest}: missing; update MODULE_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    ]);
  });
});

describe("dekto-storage dependencies", () => {
  const manifest = "crates/dekto-storage/Cargo.toml";
  const head = '[package]\nname = "dekto-storage"\n\n';
  const errorsAt = (repo) =>
    checkStorageDependencies(repo).errors.map((error) =>
      error.slice(0, error.indexOf(" is a ")),
    );

  it("fails on a UI, engine or dekto-core crate in any dependency table, however named", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "dekto-core.workspace = true",
        'tree = { package = "dekto-core", version = "0.1" }',
        "[dev-dependencies]",
        'dekto-gpui = { path = "../dekto-gpui", features = ["test-support"] }',
        "gpui_platform.workspace = true",
        "[build-dependencies]",
        'engine = { path = "../dekto-js" }',
        'rquickjs = "0.14"',
        "[features]",
        'serde = ["dekto_core/serde"]',
        "",
      ].join("\n"),
    });
    expect(errorsAt(repo)).toEqual([
      `${manifest}:6: dekto-core`,
      `${manifest}:7: dekto-core`,
      `${manifest}:9: dekto-gpui`,
      `${manifest}:9: dekto-gpui`,
      `${manifest}:10: gpui_platform`,
      `${manifest}:12: dekto-js`,
      `${manifest}:13: rquickjs`,
      `${manifest}:15: dekto_core`,
    ]);
  });

  it("fails on an HTTP or TLS crate and on dekto-updates, and says why", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "ureq.workspace = true",
        'tls = { package = "rustls", version = "0.23" }',
        'ring = "0.17"',
        'webpki-roots = "1"',
        'dekto-updates = { path = "../dekto-updates", features = ["test-support"] }',
        "",
      ].join("\n"),
    });
    expect(errorsAt(repo)).toEqual([
      `${manifest}:6: ureq`,
      `${manifest}:7: rustls`,
      `${manifest}:8: ring`,
      `${manifest}:9: webpki-roots`,
      `${manifest}:10: dekto-updates`,
      `${manifest}:10: dekto-updates`,
    ]);
    expect(checkStorageDependencies(repo).errors[0]).toBe(
      `${manifest}:6: ureq is a dependency dekto-storage must not have (AGENTS.md Layout: no UI, JS or HTTP dependency); the runner and dekto-js share it without building dekto-core, GPUI, the engine or an HTTP stack for it`,
    );
  });

  it("allows other crates, comments and the crate's own name", () => {
    const repo = withFiles({
      [manifest]: `${head}[dependencies]\nthiserror.workspace = true # unlike dekto-core or ureq\nrustix.workspace = true\nstring-ring = "1"\nmy-dekto-js = "1"\n[dev-dependencies]\nproptest.workspace = true\n`,
      "crates/dekto-runner/Cargo.toml":
        '[dependencies]\ndekto-core = { path = "../dekto-core" }\n',
    });
    expect(checkStorageDependencies(repo).errors).toEqual([]);
  });

  it("fails when the manifest is gone", () => {
    const files = { ...GOOD };
    delete files[manifest];
    expect(checkStorageDependencies(repoOf(files)).errors).toEqual([
      `${manifest}: missing; update STORAGE_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    ]);
  });
});

describe("dekto-fs dependencies", () => {
  const manifest = "crates/dekto-fs/Cargo.toml";
  const head = '[package]\nname = "dekto-fs"\n\n';
  const errorsAt = (repo) =>
    checkFsDependencies(repo).errors.map((error) =>
      error.slice(0, error.indexOf(" is a ")),
    );

  it("fails on any other dekto crate in any dependency table, however named", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "dekto-core.workspace = true",
        'store = { package = "dekto-storage", version = "0.1" }',
        "[dev-dependencies]",
        'dekto-updates = { path = "../dekto-updates", features = ["test-support"] }',
        "[build-dependencies]",
        'dekto-fs-extra = "1"',
        "[features]",
        'test-support = ["dekto_assets/test"]',
        "",
      ].join("\n"),
    });
    expect(errorsAt(repo)).toEqual([
      `${manifest}:6: dekto-core`,
      `${manifest}:7: dekto-storage`,
      `${manifest}:9: dekto-updates`,
      `${manifest}:9: dekto-updates`,
      `${manifest}:11: dekto-fs-extra`,
      `${manifest}:13: dekto_assets`,
    ]);
  });

  it("fails on a UI, engine, HTTP or TLS crate, and says why", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "gpui_platform.workspace = true",
        'rquickjs = "0.14"',
        "ureq.workspace = true",
        'tls = { package = "rustls", version = "0.23" }',
        'ring = "0.17"',
        "",
      ].join("\n"),
    });
    expect(errorsAt(repo)).toEqual([
      `${manifest}:6: gpui_platform`,
      `${manifest}:7: rquickjs`,
      `${manifest}:8: ureq`,
      `${manifest}:9: rustls`,
      `${manifest}:10: ring`,
    ]);
    expect(checkFsDependencies(repo).errors[0]).toBe(
      `${manifest}:6: gpui_platform is a dependency dekto-fs must not have (AGENTS.md Layout: std, rustix and thiserror only; no dekto, UI, JS or HTTP crate); assets, updates, storage and the runner build it without building anything of each other's`,
    );
  });

  it("allows std's neighbours, comments and the crate's own name", () => {
    const repo = withFiles({
      [manifest]: `${head}[features]\ntest-support = []\n[dependencies]\nthiserror.workspace = true # unlike dekto-core or ureq\n[target.'cfg(unix)'.dependencies]\nrustix.workspace = true\n`,
      "crates/dekto-storage/Cargo.toml":
        '[dependencies]\ndekto-fs = { path = "../dekto-fs" }\n',
    });
    expect(checkFsDependencies(repo).errors).toEqual([]);
  });

  it("fails when the manifest is gone", () => {
    const files = { ...GOOD };
    delete files[manifest];
    expect(checkFsDependencies(repoOf(files)).errors).toEqual([
      `${manifest}: missing; update FS_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    ]);
  });
});

describe("dekto-thread dependencies", () => {
  const manifest = "crates/dekto-thread/Cargo.toml";
  const head = '[package]\nname = "dekto-thread"\n\n';
  const errorsAt = (repo) =>
    checkThreadDependencies(repo).errors.map((error) =>
      error.slice(0, error.indexOf(" is a ")),
    );

  it("fails on every dependency table, for any target and in either spelling", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "[dev-dependencies]",
        "[build_dependencies]",
        "[target.'cfg(unix)'.dependencies]",
        '[ target."cfg(windows)".dev-dependencies ]',
        "[target.x86_64-apple-darwin.build-dependencies]",
        "[dependencies.libc]",
        "",
      ].join("\n"),
    });
    expect(errorsAt(repo)).toEqual([
      `${manifest}:5: dependencies`,
      `${manifest}:6: dev-dependencies`,
      `${manifest}:7: build_dependencies`,
      `${manifest}:8: target.'cfg(unix)'.dependencies`,
      `${manifest}:9: target."cfg(windows)".dev-dependencies`,
      `${manifest}:10: target.x86_64-apple-darwin.build-dependencies`,
      `${manifest}:11: dependencies`,
    ]);
    expect(checkThreadDependencies(repo).errors[0]).toBe(
      `${manifest}:5: dependencies is a dependency table dekto-thread must not have (AGENTS.md Layout: std only); dekto-net and the runner build it without building anything else`,
    );
  });

  it("fails on a dependency given as a dotted key", () => {
    const repo = withFiles({
      [manifest]: `dependencies.libc = "0.2"\n${head}[target.'cfg(unix)']\ndev-dependencies = { libc = "0.2" }\n`,
    });
    expect(errorsAt(repo)).toEqual([
      `${manifest}:1: dependencies`,
      `${manifest}:6: dev-dependencies`,
    ]);
  });

  it("allows features, lints, comments and other crates depending on it", () => {
    const repo = withFiles({
      [manifest]: `${head}# No [dependencies] table: std only.\n[features]\ntest-support = []\n[lints]\nworkspace = true\n`,
      "crates/dekto-net/Cargo.toml":
        '[dependencies]\ndekto-thread = { path = "../dekto-thread" }\n',
    });
    expect(checkThreadDependencies(repo).errors).toEqual([]);
  });

  it("fails when the manifest is gone", () => {
    const files = { ...GOOD };
    delete files[manifest];
    expect(checkThreadDependencies(repoOf(files)).errors).toEqual([
      `${manifest}: missing; update THREAD_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    ]);
  });
});

describe("dekto-net dependencies", () => {
  const manifest = "crates/dekto-net/Cargo.toml";
  const head = '[package]\nname = "dekto-net"\n\n';

  it("fails on dekto-js, dekto-gpui, gpui or rquickjs in any table, however named", () => {
    const repo = withFiles({
      [manifest]: [
        head,
        "[dependencies]",
        "dekto-js.workspace = true",
        'engine = { package = "rquickjs", version = "0.14" }',
        "[dev-dependencies]",
        'dekto-gpui = { path = "../dekto-gpui", features = ["test-support"] }',
        "[build-dependencies]",
        "gpui_platform.workspace = true",
        "[features]",
        'x = ["dekto_js/serde"]',
        "",
      ].join("\n"),
    });
    expect(
      checkNetDependencies(repo).errors.map((error) =>
        error.slice(0, error.indexOf(" is a ")),
      ),
    ).toEqual([
      `${manifest}:6: dekto-js`,
      `${manifest}:7: rquickjs`,
      `${manifest}:9: dekto-gpui`,
      `${manifest}:9: dekto-gpui`,
      `${manifest}:11: gpui_platform`,
      `${manifest}:13: dekto_js`,
    ]);
  });

  it("says why", () => {
    const repo = withFiles({
      [manifest]: `${head}[dependencies]\ngpui.workspace = true\n`,
    });
    expect(checkNetDependencies(repo).errors).toEqual([
      `${manifest}:5: gpui is a dependency dekto-net must not have (AGENTS.md Layout: no UI or JS dependency); the runner joins the client to dekto-js`,
    ]);
  });

  it("allows dekto-core, HTTP crates and comments", () => {
    const repo = withFiles({
      [manifest]: `${head}[dependencies]\ndekto-core = { path = "../dekto-core" } # not dekto-js or dekto-updates\nureq.workspace = true\nflate2.workspace = true\nmy-dekto-js = "1"\n`,
    });
    expect(checkNetDependencies(repo).errors).toEqual([]);
  });

  it("fails on dekto-updates, which depends on dekto-net, even as a dev-dependency", () => {
    const repo = withFiles({
      [manifest]: `${head}[dev-dependencies]\ndekto-updates = { path = "../dekto-updates", features = ["test-support"] }\n`,
    });
    const reason =
      "dekto-updates depends on dekto-net, so dekto-net must not depend on it, not even for tests; put shared test support in dekto_net::testing";
    // The name and its path each count, as for the UI and JS crates.
    expect(checkNetDependencies(repo).errors).toEqual([
      `${manifest}:5: ${reason}`,
      `${manifest}:5: ${reason}`,
    ]);
  });

  it("fails when the manifest is gone", () => {
    const files = { ...GOOD };
    delete files[manifest];
    expect(checkNetDependencies(repoOf(files)).errors).toEqual([
      `${manifest}: missing; update NET_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    ]);
  });
});

describe("GPUI-free list modules", () => {
  const index = "crates/dekto-gpui/src/retained/list_index.rs";

  it("fails when a list module or a file in its directory names GPUI", () => {
    const repo = withFiles({
      [index]: "use dekto_core::NodeId;\nuse gpui::Pixels;\n",
      "crates/dekto-gpui/src/retained/list_anchor/tests.rs":
        "fn edge(_: gpui::Bounds<f32>) {}\n",
    });
    expect(checkGpuiFreeModules(repo).errors).toEqual([
      "crates/dekto-gpui/src/retained/list_anchor/tests.rs:1: gpui:: names GPUI in list math that must stay engine-free (GPUI_FREE_MODULES in scripts/check-repo.mjs); pass the values in from the list module",
      `${index}:2: use gpui names GPUI in list math that must stay engine-free (GPUI_FREE_MODULES in scripts/check-repo.mjs); pass the values in from the list module`,
    ]);
  });

  it("allows GPUI in comments, strings and the other list modules", () => {
    const repo = withFiles({
      [index]:
        '// Unlike gpui::Pixels, rows are plain numbers.\nconst NOTE: &str = "use gpui::px";\n',
      "crates/dekto-gpui/src/retained/list.rs": "use gpui::Pixels;\n",
      "crates/dekto-gpui/src/retained/list_indexes.rs": "use gpui::Pixels;\n",
    });
    expect(checkGpuiFreeModules(repo).errors).toEqual([]);
  });

  it("fails when a listed module is gone", () => {
    const files = { ...GOOD };
    delete files[index];
    expect(checkGpuiFreeModules(repoOf(files)).errors).toEqual([
      `${index}: missing; update GPUI_FREE_MODULES in scripts/check-repo.mjs if the module moved`,
    ]);
  });
});

describe("file sizes", () => {
  const limit = FILE_SIZE_LIMIT;

  it("fails on an unlisted file over the limit and allows one at it", () => {
    const repo = withFiles({
      "crates/dekto-core/src/big.rs": lines(limit + 1),
      "packages/dekto/src/edge.ts": lines(limit),
    });
    expect(checkFileSizes(repo, ALLOW).errors).toEqual([
      `crates/dekto-core/src/big.rs: ${limit + 1} lines, over the ${limit}-line limit; split it (the allowlist in scripts/check-repo.allow.json is only for files that were already over)`,
    ]);
  });

  it("fails when a listed file grows", () => {
    const repo = withFiles({
      "examples/gallery/src/index.tsx": lines(limit + 10),
    });
    const allow = {
      ...ALLOW,
      fileSize: { "examples/gallery/src/index.tsx": limit + 9 },
    };
    expect(checkFileSizes(repo, allow).errors).toEqual([
      `examples/gallery/src/index.tsx: grew from ${limit + 9} to ${limit + 10} lines; listed files may only shrink, so move code out until it is at most ${limit + 9}`,
    ]);
  });

  it("only notes a listed file that shrank, fell under the limit or went away", () => {
    const repo = withFiles({
      "crates/dekto-core/src/a.rs": lines(limit + 5),
      "crates/dekto-core/src/b.rs": lines(10),
    });
    const allow = {
      ...ALLOW,
      fileSize: {
        "crates/dekto-core/src/a.rs": limit + 8,
        "crates/dekto-core/src/b.rs": limit + 8,
        "crates/dekto-core/src/c.rs": limit + 8,
      },
    };
    const result = checkFileSizes(repo, allow);
    expect(result.errors).toEqual([]);
    expect(result.notices).toEqual([
      `crates/dekto-core/src/a.rs: shrank to ${limit + 5} lines; lower its entry in scripts/check-repo.allow.json from ${limit + 8}`,
      "crates/dekto-core/src/b.rs: 10 lines, under the limit now; remove it from scripts/check-repo.allow.json",
      "crates/dekto-core/src/c.rs: listed in scripts/check-repo.allow.json but gone; remove it",
    ]);
  });

  it("counts lines the way wc -l does", () => {
    expect([
      lineCount(""),
      lineCount("a"),
      lineCount("a\n"),
      lineCount("a\nb"),
    ]).toEqual([0, 1, 1, 2]);
  });
});

describe("dekto-gpui test hooks", () => {
  const hooks = (cfgTest, testCount) => ({
    ...ALLOW,
    gpuiTestHooks: { cfgTest, testCount },
  });

  it("fails over a ceiling and names the files with the most hooks", () => {
    const repo = withFiles({
      "crates/dekto-gpui/src/a.rs":
        "#[cfg(test)]\nmod x;\n#[cfg(\n    test\n)]\nfn y() { test_count!(self.y); }\n",
      "crates/dekto-gpui/src/b.rs": "#[cfg(test)]\nuse z;\n",
    });
    expect(checkTestHooks(repo, hooks(2, 0)).errors).toEqual([
      'crates/dekto-gpui/src: 3 #[cfg(test)] attributes in production files, over the ceiling of 2 in scripts/check-repo.allow.json; move the test code into a test file (docs/gpui/README.md "Test hooks in production files"). Most: crates/dekto-gpui/src/a.rs 2, crates/dekto-gpui/src/b.rs 1',
      'crates/dekto-gpui/src: 1 test_count! call sites in production files, over the ceiling of 0 in scripts/check-repo.allow.json; move the test code into a test file (docs/gpui/README.md "Test hooks in production files"). Most: crates/dekto-gpui/src/a.rs 1',
    ]);
  });

  it("skips comments, strings, macro bodies, any(test) gates and test files", () => {
    const hooked = "#[cfg(test)]\nfn f() { test_count!(self.f); }\n";
    const repo = withFiles({
      "crates/dekto-gpui/src/lib.rs": [
        "// #[cfg(test)] and test_count!(x) in a comment",
        'const A: &str = "#[cfg(test)] test_count!(x)";',
        '#[cfg(any(test, feature = "test-support"))]',
        "macro_rules! test_count {",
        "    ($counter:expr) => { test_count!($counter, 1) };",
        "}",
        "",
      ].join("\n"),
      "crates/dekto-gpui/src/tests/a.rs": hooked,
      "crates/dekto-gpui/src/retained/tests.rs": hooked,
      "crates/dekto-gpui/src/retained/list/oracle_tests.rs": hooked,
      "crates/dekto-gpui/src/test_support/headless.rs": hooked,
      "crates/dekto-core/src/tree.rs": hooked,
    });
    const result = checkTestHooks(repo, ALLOW);
    expect(result.errors).toEqual([]);
    // The fixture's production files: lib.rs and each GPUI-free module.
    expect(result.summary).toBe(
      `0 #[cfg(test)] attributes, 0 test_count! call sites in ${1 + GPUI_FREE_MODULES.length} production files`,
    );
  });

  it("only notes a count under its ceiling, and fails without ceilings", () => {
    const result = checkTestHooks(repoOf(GOOD), hooks(4, 0));
    expect(result.errors).toEqual([]);
    expect(result.notices).toEqual([
      "crates/dekto-gpui/src: 0 #[cfg(test)] attributes in production files; lower gpuiTestHooks.cfgTest in scripts/check-repo.allow.json from 4",
    ]);
    const { gpuiTestHooks: _, ...unlisted } = ALLOW;
    expect(checkTestHooks(repoOf(GOOD), unlisted).errors).toEqual([
      "scripts/check-repo.allow.json: gpuiTestHooks.cfgTest must be the ceiling for #[cfg(test)] attributes in dekto-gpui production files (0 today)",
      "scripts/check-repo.allow.json: gpuiTestHooks.testCount must be the ceiling for test_count! call sites in dekto-gpui production files (0 today)",
    ]);
  });
});

describe("dekto-gpui node tables", () => {
  const nodes = "crates/dekto-gpui/src/retained/nodes.rs";
  const advice =
    "keys a std table by node identity; use dekto_core::NodeMap or NodeSet (crates/dekto-core/src/node_hash.rs)";

  it("fails on a std map or set keyed by NodeId, however its path is spelled", () => {
    const repo = withFiles({
      [nodes]: [
        "struct Rows {",
        "    rows: HashMap<NodeId, Row>,",
        "    live: std::collections::HashSet<dekto_core::NodeId>,",
        "    seen: HashSet<",
        "        NodeId,",
        "    >,",
        "}",
        "fn edges() { let _ = HashMap::<::dekto_core::NodeId, u8>::new(); }",
        "",
      ].join("\n"),
    });
    expect(checkNodeTables(repo).errors).toEqual([
      `${nodes}:2: HashMap<NodeId ${advice}`,
      `${nodes}:3: HashSet<dekto_core::NodeId ${advice}`,
      `${nodes}:4: HashSet<NodeId ${advice}`,
      `${nodes}:8: HashMap::<::dekto_core::NodeId ${advice}`,
    ]);
  });

  it("allows node tables, other keys, accesskit ids, comments, strings and test files", () => {
    const repo = withFiles({
      [nodes]: [
        "// Not a HashMap<NodeId, Row>: see node_hash.rs.",
        'const NOTE: &str = "HashSet<NodeId>";',
        "struct Rows {",
        "    rows: NodeMap<Row>,",
        "    live: NodeSet,",
        "    slots: HashMap<Slot, NodeId>,",
        "    owners: HashMap<RowOwner, u8>,",
        "    ids: HashSet<NodeIdRange>,",
        "    a11y: HashMap<accesskit::NodeId, u8>,",
        "}",
        "",
      ].join("\n"),
      "crates/dekto-gpui/src/retained/nodes/tests.rs":
        "fn rows() -> HashMap<NodeId, u8> { HashMap::new() }\n",
      "crates/dekto-gpui/src/test_support/shapes.rs":
        "fn rows() -> HashSet<NodeId> { HashSet::new() }\n",
      "crates/dekto-core/src/tree.rs":
        "fn rows() -> HashSet<NodeId> { HashSet::new() }\n",
    });
    expect(checkNodeTables(repo).errors).toEqual([]);
  });
});

describe("test crate roots", () => {
  it("fails on a crate root whose inner attributes lack #![cfg(test)]", () => {
    const repo = withFiles({
      "crates/dekto-core/tests/tree.rs":
        '//! Tree tests.\n#![cfg(feature = "serde")]\nuse dekto_core::Tree;\n',
      "crates/dekto-gpui/tests/memory/main.rs":
        "/* #![cfg(test)] */\n#[test]\nfn bounded() {}\n",
    });
    expect(checkTestCrateRoots(repo).errors).toEqual([
      "crates/dekto-core/tests/tree.rs: an integration test crate root must open with #![cfg(test)] (after comments and other inner attributes), so clippy reads it as test code",
      "crates/dekto-gpui/tests/memory/main.rs: an integration test crate root must open with #![cfg(test)] (after comments and other inner attributes), so clippy reads it as test code",
    ]);
  });

  it("reads past comments and a feature gate, and skips files that are not roots", () => {
    const repo = withFiles({
      "crates/dekto-core/tests/tree.rs":
        '// Licence.\n//! Tree tests.\n\n#![cfg(feature = "serde")]\n// Clippy reads the crate as test code.\n#! [ cfg( test ) ]\nuse dekto_core::Tree;\n',
      "crates/dekto-core/tests/integration/main.rs":
        "#![cfg(test)]\nmod support;\n",
      "crates/dekto-core/tests/integration/support.rs": "pub fn id() {}\n",
      "crates/dekto-gpui/src/tests/list.rs": "#[test]\nfn rows() {}\n",
    });
    const result = checkTestCrateRoots(repo);
    expect(result.errors).toEqual([]);
    expect(result.summary).toBe("2 crate roots");
  });
});

describe("fixture versions", () => {
  const ordinary = "fixtures/protocol/lifecycle.json";
  const versionTest = "fixtures/protocol/stepper.json";
  const batch = { version: 3, ops: [] };

  it("fails on a version in an ordinary fixture, in a step or a golden batch", () => {
    const repo = withFiles({
      [ordinary]: JSON.stringify({
        steps: [{ batch: { ops: [] } }, { batch }],
      }),
      "fixtures/reconciler/image.json": JSON.stringify({
        batches: Array(5).fill(batch),
      }),
    });
    expect(checkFixtureVersions(repo).errors).toEqual([
      `${ordinary}: version members: 1 (steps[1].batch), but FIXTURE_VERSIONS in scripts/check-repo.mjs allows 0; remove the version, the fixture loaders add the current one`,
      "fixtures/reconciler/image.json: version members: 5 (batches[0], batches[1], batches[2], …), but FIXTURE_VERSIONS in scripts/check-repo.mjs allows 0; remove the version, the fixture loaders add the current one",
    ]);
  });

  it("holds a version-test fixture to its count and to existing", () => {
    const stated = (count) =>
      checkFixtureVersions(
        withFiles({
          [versionTest]: JSON.stringify({
            steps: Array(count).fill({ batch }),
          }),
        }),
      ).errors;
    expect(stated(2)).toEqual([
      `${versionTest}: version members: 2 (steps[0].batch, steps[1].batch), but FIXTURE_VERSIONS in scripts/check-repo.mjs allows 1; remove the version, the fixture loaders add the current one`,
    ]);
    expect(stated(0)).toEqual([
      `${versionTest}: version members: 0, but FIXTURE_VERSIONS in scripts/check-repo.mjs lists 1; lower or remove its entry`,
    ]);
    const { [versionTest]: _, ...unlisted } = GOOD;
    expect(checkFixtureVersions(repoOf(unlisted)).errors).toEqual([
      `${versionTest}: missing; update FIXTURE_VERSIONS in scripts/check-repo.mjs if the fixture moved`,
    ]);
  });

  it("accepts unversioned batches, listed versions and the word as a value", () => {
    const repo = withFiles({
      [ordinary]: JSON.stringify({
        steps: [
          { batch: { ops: [] }, error: { reason: { code: "version" } } },
          { batch: [34, []], decode_error: true },
        ],
      }),
      "fixtures/protocol/README.md": '`{ "batch": { "version": 3 } }`\n',
      "packages/dekto/package.json": '{ "version": "0.0.0" }\n',
    });
    const result = checkFixtureVersions(repo);
    expect(result.errors).toEqual([]);
    // The ordinary fixture and each listed one.
    const listed = Object.keys(FIXTURE_VERSIONS).length;
    expect(result.summary).toBe(
      `${listed + 1} fixtures, ${listed} test versions`,
    );
  });

  it("fails on the expected version of a step's version error", () => {
    const step = (reason) => ({ batch: { ops: [] }, error: { reason } });
    const repo = withFiles({
      [ordinary]: JSON.stringify({
        steps: [
          step({ code: "version", actual: 3 }),
          step({ code: "version", actual: 3, expected: 4 }),
          step({ code: "missing", expected: 4 }),
        ],
        reason_cases: [{ value: { code: "version", expected: 4 } }],
      }),
    });
    expect(checkFixtureVersions(repo).errors).toEqual([
      `${ordinary}: steps[1].error.reason states \`expected\`; remove it, the fixture loaders add the current version`,
    ]);
  });

  it("reports a fixture that is not JSON", () => {
    const [error] = checkFixtureVersions(
      withFiles({ [ordinary]: '{ "steps": [' }),
    ).errors;
    expect(error).toMatch(/^fixtures\/protocol\/lifecycle\.json: not JSON: ./);
  });
});

/** Every duplicate the check reports, whether it fails the check or only notes it. */
function reportedDuplicates(repo) {
  const result = checkDuplicateHelpers(repo, ALLOW);
  return [...result.errors, ...result.notices];
}

describe("duplicate test helpers", () => {
  const rustHelper = (comment) =>
    `// ${comment}\nfn id(raw: u32) -> NodeId {\n    // "}" in a comment\n    NodeId::new(raw, "{")\n}\n`;

  it(`reports a helper copied into three test files${DUPLICATES_FAIL ? "" : " (report-only)"}`, () => {
    const repo = withFiles({
      "crates/dekto-core/tests/a.rs": rustHelper("one"),
      "crates/dekto-core/tests/b.rs": rustHelper("two"),
      "crates/dekto-gpui/src/tests/c.rs": `${rustHelper("three").replace("    NodeId", "NodeId")}`,
      "crates/dekto-core/src/not_a_test.rs": rustHelper("four"),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    const reported = DUPLICATES_FAIL ? result.errors : result.notices;
    expect(reported).toEqual([
      "crates/dekto-core/tests/a.rs: fn id has the same body in 3 test files (crates/dekto-core/tests/a.rs, crates/dekto-core/tests/b.rs, crates/dekto-gpui/src/tests/c.rs); move it into a shared test-support module",
    ]);
  });

  it("counts `<topic>_tests.rs` files as test files", () => {
    const repo = withFiles({
      "crates/dekto-core/tests/a.rs": rustHelper("one"),
      "crates/dekto-core/tests/b.rs": rustHelper("two"),
      "crates/dekto-gpui/src/retained/list/sticky_tests.rs":
        rustHelper("three"),
      "crates/dekto-core/src/contests.rs": rustHelper("not a test file"),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toEqual([
      "crates/dekto-core/tests/a.rs: fn id has the same body in 3 test files (crates/dekto-core/tests/a.rs, crates/dekto-core/tests/b.rs, crates/dekto-gpui/src/retained/list/sticky_tests.rs); move it into a shared test-support module",
    ]);
    // The good tree adds one test file; the look-alike is not counted.
    expect(result.summary).toMatch(/^1 copied groups in 4 test files/);
  });

  it("counts files under `test_support/` as test files", () => {
    const repo = withFiles({
      "crates/dekto-core/tests/a.rs": rustHelper("one"),
      "crates/dekto-core/tests/b.rs": rustHelper("two"),
      "crates/dekto-gpui/src/test_support/headless.rs": rustHelper("three"),
      "crates/dekto-gpui/src/my_test_support/shapes.rs":
        rustHelper("not a test file"),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toEqual([
      "crates/dekto-core/tests/a.rs: fn id has the same body in 3 test files (crates/dekto-core/tests/a.rs, crates/dekto-core/tests/b.rs, crates/dekto-gpui/src/test_support/headless.rs); move it into a shared test-support module",
    ]);
    // The good tree adds one test file; the look-alike is not counted.
    expect(result.summary).toMatch(/^1 copied groups in 4 test files/);
  });

  it("finds TypeScript functions across type annotations and template literals", () => {
    const helper =
      // biome-ignore lint/suspicious/noTemplateCurlyInString: the fixture is TypeScript source holding a template literal
      "function realm(options: { a: number }): Promise<{ b: string }> {\n  return `${options.a}}`;\n}\n";
    const repo = withFiles({
      "packages/dekto/src/a.test.ts": helper,
      "packages/dekto/src/b.test.ts": `// copy\n${helper}`,
      "examples/gallery/src/c.test.tsx": helper.replace("  return", "return"),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toHaveLength(1);
    expect(result.summary).toMatch(
      /^1 copied groups in 4 test files.*: realm×3$/,
    );
  });

  it("does not report two copies, different bodies or allowlisted names", () => {
    const repo = withFiles({
      "crates/dekto-core/tests/a.rs": rustHelper("one"),
      "crates/dekto-core/tests/b.rs": rustHelper("two"),
      "crates/dekto-core/tests/c.rs": rustHelper("three").replace(
        "NodeId::new",
        "NodeId::from",
      ),
      "packages/dekto/src/a.test.ts": "function batch() { return 1; }\n",
      "packages/dekto/src/b.test.ts": "function batch() { return 1; }\n",
      "packages/dekto/src/c.test.ts": "function batch() { return 1; }\n",
    });
    const result = checkDuplicateHelpers(repo, {
      ...ALLOW,
      duplicates: ["batch"],
    });
    expect([...result.errors, ...result.notices]).toEqual([]);
  });

  it("groups Rust copies that differ only in string, char or numeric literals", () => {
    const tempDirectory = (prefix, counter) =>
      `fn new() -> io::Result<PathBuf> {\n    let path = temp_dir().join(format!("${prefix}-{}", ${counter}));\n    create_dir(&path)?;\n    Ok(path)\n}\n`;
    const repo = withFiles({
      "crates/dekto-gpui/src/tests/a.rs": tempDirectory("dekto-image", "1"),
      "crates/dekto-runner/src/tests.rs": tempDirectory(
        "dekto-runner-image",
        "0x2A",
      ),
      "crates/dekto-updates/tests/c.rs": tempDirectory(
        String.raw`dekto-\"fixture\"`,
        "3.5e2_f64",
      ).replace("Ok(path)", "Ok(path) // 'x' in a comment"),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toEqual([
      "crates/dekto-gpui/src/tests/a.rs: fn new has the same body in 3 test files (crates/dekto-gpui/src/tests/a.rs, crates/dekto-runner/src/tests.rs, crates/dekto-updates/tests/c.rs); move it into a shared test-support module",
    ]);
    // Char literals and range bounds are masked too, and a brace in a char is no brace.
    const masked = (range, char) =>
      `fn pick(items: &[char]) -> bool {\n    items[${range}].contains(&${char})\n}\n`;
    const ranges = withFiles({
      "crates/dekto-core/tests/a.rs": masked("0..10", "'a'"),
      "crates/dekto-core/tests/b.rs": masked("1..5", String.raw`'\n'`),
      "crates/dekto-core/tests/c.rs": masked("2..3", "'}'"),
    });
    expect(reportedDuplicates(ranges)).toHaveLength(1);
  });

  it("keeps Rust copies apart that differ in a tuple field, a name or a static", () => {
    const field = (index) =>
      `fn second(pair: (u8, u8)) -> u8 {\n    pair.${index}\n}\n`;
    const fields = withFiles({
      "crates/dekto-core/tests/a.rs": field("0"),
      "crates/dekto-core/tests/b.rs": field("1"),
      "crates/dekto-core/tests/c.rs": field("1"),
    });
    expect(reportedDuplicates(fields)).toEqual([]);
    // The temp-directory constructors copied across crates differ in their counter
    // statics, not only in a prefix string; that is no literal-only copy.
    const counter = (name) =>
      `fn new() -> PathBuf {\n    temp_dir().join(format!("d-{}", ${name}.fetch_add(1, Relaxed)))\n}\n`;
    const statics = withFiles({
      "crates/dekto-gpui/src/tests/a.rs": counter("NEXT_ROOT"),
      "crates/dekto-runner/src/tests.rs": counter("NEXT_IMAGE_DIRECTORY"),
      "crates/dekto-runner/tests/support/mod.rs": counter("NEXT_DIRECTORY"),
    });
    expect(reportedDuplicates(statics)).toEqual([]);
  });

  it("skips Rust bodies that are one literal and leaves TypeScript literals compared", () => {
    const named = (literal) =>
      `impl Module for M {\n    fn name(&self) -> &str {\n        ${literal}\n    }\n}\n`;
    const names = withFiles({
      "crates/dekto-module/src/tests/a.rs": named('"a"'),
      "crates/dekto-runner/src/tests/b.rs": named('"b"'),
      "crates/dekto-gpui/src/tests/c.rs": named('r#"c"#'),
    });
    expect(reportedDuplicates(names)).toEqual([]);
    const drain = (limit) =>
      `function drain() {\n  if (++count > ${limit}) throw new Error("Unsettled");\n}\n`;
    const typescript = withFiles({
      "packages/dekto/src/a.test.ts": drain("1000"),
      "packages/dekto/src/b.test.ts": drain("100_000"),
      "packages/dekto/src/c.test.ts": drain("10"),
    });
    expect(reportedDuplicates(typescript)).toEqual([]);
  });

  it("skips empty bodies, such as trait methods a test implements as no-ops", () => {
    const observer =
      "impl Observer for Recorder {\n    fn focus_moved(&mut self, _: NodeId) {}\n}\n";
    const repo = withFiles({
      "crates/dekto-gpui/src/retained/a11y/tests.rs": observer,
      "crates/dekto-gpui/src/retained/a11y/semantics_tests.rs": observer,
      "crates/dekto-gpui/src/tests/outline_a11y.rs": observer,
      "packages/dekto/src/a.test.ts": "function noop() {}\n",
      "packages/dekto/src/b.test.ts": "function noop() {\n}\n",
      "packages/dekto/src/c.test.ts": "function noop() { }\n",
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toEqual([]);
  });

  it("groups a one-line inherent method only with methods of the same `impl` type", () => {
    const method = (header) =>
      `${header} {\n    fn take_events(&mut self) -> Vec<Event> {\n        std::mem::take(&mut *self.events.borrow_mut())\n    }\n}\n`;
    const different = withFiles({
      "crates/dekto-gpui/src/test_support/headless.rs": method("impl Headless"),
      "crates/dekto-gpui/src/tests/layer_motion.rs": method("impl View"),
      "crates/dekto-gpui/src/tests/typing.rs": method("impl Harness"),
    });
    const kept = checkDuplicateHelpers(different, ALLOW);
    expect([...kept.errors, ...kept.notices]).toEqual([]);
    // The same `impl` type, under other generics or a `where` clause, still counts as
    // one copied helper.
    const same = withFiles({
      "crates/dekto-gpui/src/tests/a.rs": method("impl Harness"),
      "crates/dekto-gpui/src/tests/b.rs": method(
        "#[cfg(test)]\nimpl<'a> Harness where Self: 'a",
      ),
      "crates/dekto-gpui/src/tests/c.rs": `fn other() -> impl Fn() { || {} }\n${method("impl Harness")}`,
    });
    const copied = checkDuplicateHelpers(same, ALLOW);
    expect([...copied.errors, ...copied.notices]).toEqual([
      "crates/dekto-gpui/src/tests/a.rs: fn take_events has the same body in 3 test files (crates/dekto-gpui/src/tests/a.rs, crates/dekto-gpui/src/tests/b.rs, crates/dekto-gpui/src/tests/c.rs); move it into a shared test-support module",
    ]);
  });
  it("groups a trait-impl method with the same trait's, whatever the type", () => {
    const guard = (header) =>
      `${header} {\n    fn drop(&mut self) {\n        let _ = std::fs::remove_dir_all(&self.0);\n    }\n}\n`;
    const repo = withFiles({
      "crates/dekto-gpui/tests/image_loading.rs": guard(
        "impl Drop for TestRoot",
      ),
      "crates/dekto-runner/src/tests.rs": guard(
        "impl Drop for ImageTestDirectory",
      ),
      "crates/dekto-runner/tests/dev.rs": guard(
        "#[cfg(test)]\nimpl<'a> Drop for Directory<'a> where Self: 'a",
      ),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toEqual([
      "crates/dekto-gpui/tests/image_loading.rs: fn drop has the same body in 3 test files (crates/dekto-gpui/tests/image_loading.rs, crates/dekto-runner/src/tests.rs, crates/dekto-runner/tests/dev.rs); move it into a shared test-support module",
    ]);
    // Another trait's method of the same name and body is a different helper.
    const other = withFiles({
      "crates/dekto-gpui/tests/a.rs": guard("impl Drop for TestRoot"),
      "crates/dekto-gpui/tests/b.rs": guard("impl Drop for Directory"),
      "crates/dekto-gpui/tests/c.rs": guard("impl Cleanup for TestRoot"),
    });
    const kept = checkDuplicateHelpers(other, ALLOW);
    expect([...kept.errors, ...kept.notices]).toEqual([]);
  });

  it("groups an inherent method of several lines across `impl` types", () => {
    const method = (header) =>
      `${header} {\n    fn handler<R>(&mut self, call: impl FnOnce(&mut Surface) -> R) -> R {\n        let entity = self.entity.clone();\n        self.cx\n            .update(|_, cx| entity.update(cx, |surface, _| call(surface)))\n    }\n}\n`;
    const repo = withFiles({
      "crates/dekto-gpui/src/tests/composition.rs": method("impl Pair"),
      "crates/dekto-gpui/src/tests/multiline_scroll.rs": method("impl Harness"),
      "crates/dekto-gpui/src/tests/typing.rs": method("impl Field"),
    });
    const result = checkDuplicateHelpers(repo, ALLOW);
    expect([...result.errors, ...result.notices]).toEqual([
      "crates/dekto-gpui/src/tests/composition.rs: fn handler has the same body in 3 test files (crates/dekto-gpui/src/tests/composition.rs, crates/dekto-gpui/src/tests/multiline_scroll.rs, crates/dekto-gpui/src/tests/typing.rs); move it into a shared test-support module",
    ]);
    // A comment line in the body does not make a one-line body several lines long.
    const commented = withFiles({
      "crates/dekto-gpui/src/test_support/headless.rs":
        "impl Headless {\n    fn take_events(&mut self) -> Vec<Event> {\n        // Oldest first.\n        std::mem::take(&mut *self.events.borrow_mut())\n    }\n}\n",
      "crates/dekto-gpui/src/tests/layer_motion.rs":
        "impl View {\n    fn take_events(&mut self) -> Vec<Event> {\n        std::mem::take(&mut *self.events.borrow_mut())\n    }\n}\n",
      "crates/dekto-gpui/src/tests/typing.rs":
        "impl Field {\n    fn take_events(&mut self) -> Vec<Event> { std::mem::take(&mut *self.events.borrow_mut()) }\n}\n",
    });
    const kept = checkDuplicateHelpers(commented, ALLOW);
    expect([...kept.errors, ...kept.notices]).toEqual([]);
  });
});

describe("stage tags in comments", () => {
  it("does not count IDs inside strings, raw strings, templates or regexes", () => {
    const repo = withFiles({
      "crates/dekto-core/src/tree.rs": `const A: &str = "// ${UNKNOWN}";\nconst B: &str = r#"/* ${UNKNOWN} */"#;\nfn c<'a>(x: &'a u8) -> char { '"' }\n// ${OTHER}\n`,
      "packages/dekto/src/a.ts": `const a = \`x \${'}'} // ${UNKNOWN} \${\`/* ${UNKNOWN} */\`}\`;\nconst b = /\\/\\/ ${UNKNOWN}/;\n`,
    });
    expect(countStageTags(repo, ALLOW).summary).toBe(
      "2 (report-only): crates/dekto-core 2",
    );
  });

  it("counts IDs in comments by crate or package and never fails", () => {
    const repo = withFiles({
      "crates/dekto-gpui/src/a.rs":
        '// CUA-4 and CUA-4, UTF-8 too\nconst A: &str = "CUA-4";\n',
      "packages/dekto/src/a.ts": "// CUA-4\n",
    });
    const result = countStageTags(repo, ALLOW);
    expect(result.errors).toEqual([]);
    expect(result.summary).toBe(
      "4 (report-only): crates/dekto-gpui 2, crates/dekto-core 1, packages/dekto 1",
    );
  });
});

describe("lexRust", () => {
  it("separates lifetimes, char literals, nested comments and raw strings", () => {
    const text = "fn a<'b>() { 'c'; '\\''; /* x /* y */ z */ br##\"q\"#\"## }";
    const kinds = lexRust(text)
      .filter((span) => span.kind !== "code")
      .map((span) => [span.kind, text.slice(span.start, span.end)]);
    expect(kinds).toEqual([
      ["literal", "'c'"],
      ["literal", "'\\''"],
      ["comment", "/* x /* y */ z */"],
      ["literal", 'br##"q"#"##'],
    ]);
  });
});

describe("the command line", () => {
  const script = fileURLToPath(new URL("./check-repo.mjs", import.meta.url));
  const roots = [];

  // A temporary directory is not a git checkout, so these runs also cover the
  // filesystem walk that replaces `git ls-files`.
  function tree(files) {
    const root = mkdtempSync(join(tmpdir(), "check-repo-"));
    roots.push(root);
    const all = {
      ...files,
      "scripts/check-repo.allow.json": JSON.stringify(ALLOW),
    };
    for (const [path, text] of Object.entries(all)) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), text);
    }
    return root;
  }

  function run(entry, args) {
    return spawnSync(process.execPath, [entry, ...args], { encoding: "utf8" });
  }

  afterEach(() => {
    for (const root of roots.splice(0)) {
      rmSync(root, { recursive: true, force: true });
    }
  });

  it("exits 0 on a good tree and 1 with an error line on a bad one", () => {
    const good = run(script, ["--root", tree(GOOD)]);
    expect(good.status).toBe(0);
    expect(good.stdout).toMatch(/^check-repo: passed in \d+ ms$/m);
    const bad = run(script, [
      "--root",
      tree({ ...GOOD, "AGENTS.md": `${GOOD["AGENTS.md"]}[gone](gone.md)\n` }),
    ]);
    expect(bad.status).toBe(1);
    expect(bad.stderr).toMatch(
      /^error: AGENTS\.md:\d+: link gone\.md points at gone\.md, which does not exist$/m,
    );
    expect(bad.stdout).toMatch(/^check-repo: 1 failures in \d+ ms$/m);
  });

  it("exits 2 on an unknown argument", () => {
    const result = run(script, ["--fix"]);
    expect(result.status).toBe(2);
    expect(result.stderr).toContain("check-repo: unknown argument --fix");
  });

  it("runs when started through a symlinked path", () => {
    const root = tree(GOOD);
    const link = join(root, "linked-scripts");
    symlinkSync(dirname(script), link);
    const result = run(join(link, "check-repo.mjs"), ["--root", root]);
    expect(result.status).toBe(0);
    expect(result.stdout).toMatch(/^check-repo: passed/m);
  });
});

describe("checkReleaseVersions", () => {
  it("accepts one version everywhere and ignores registry crates", () => {
    const result = checkReleaseVersions(repoOf(GOOD));
    expect(result.errors).toEqual([]);
    expect(result.summary).toBe(
      "1.2.3 in 4 packages, 2 locks and the renderer",
    );
  });

  it("names each place whose version is another", () => {
    const repo = withFiles({
      "packages/dekto-cli/package.json": '{ "version": "1.2.4" }\n',
      "packages/create-dekto/package.json": '{ "version": "1.2.2" }\n',
      "examples/native/native/Cargo.lock": lockOf("1.2.2"),
      "packages/dekto/src/host-config.ts": '    rendererVersion: "0.0.0",\n',
    });
    const why =
      "but Cargo.toml's [workspace.package] is 1.2.3; one release has one version";
    expect(checkReleaseVersions(repo).errors).toEqual([
      `packages/dekto-cli/package.json: version 1.2.4, ${why}`,
      `packages/create-dekto/package.json: version 1.2.2, ${why}`,
      `examples/native/native/Cargo.lock dekto-core: version 1.2.2, ${why}`,
      `packages/dekto/src/host-config.ts rendererVersion: version 0.0.0, ${why}`,
    ]);
  });

  it("fails without a workspace version or a lock of the workspace", () => {
    expect(
      checkReleaseVersions(withFiles({ "Cargo.toml": "[workspace]\n" })).errors,
    ).toEqual([
      'Cargo.toml: no version = "…" in [workspace.package]; the runner states that version',
    ]);
    expect(
      checkReleaseVersions(withFiles({ "Cargo.lock": "version = 4\n" })).errors,
    ).toEqual(["Cargo.lock: names no dekto-* crate of this workspace"]);
  });
});
