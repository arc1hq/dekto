import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

// Writes, or with --check compares, the notices of the third-party code the runner links and
// an app's bundle carries: one text file the runner package ships and `dekto package` copies
// into every app. The facts come from `cargo tree`, `cargo metadata` and the licence files in
// the packages themselves; this script decides nothing a licence says.

const ROOT = fileURLToPath(new URL("..", import.meta.url));

/** The committed file, relative to the repository; the runner package carries it. */
export const NOTICES_FILE =
  "packages/runner-darwin-arm64/THIRD-PARTY-NOTICES.txt";

/** The runner this file is for: the release build of the prebuilt runner package. */
export const RUNNER_CRATE = "dekto-runner";
export const RUNNER_TARGET = "aarch64-apple-darwin";

/**
 * Every licence a linked crate or bundled package may be under, with why it is accepted.
 * A licence outside this list fails the script, naming the crate.
 */
export const ALLOWED = new Map([
  ["MIT", "permissive"],
  ["Apache-2.0", "permissive"],
  [
    "Apache-2.0 WITH LLVM-exception",
    "permissive; the exception only waives terms",
  ],
  ["BSD-2-Clause", "permissive"],
  ["BSD-3-Clause", "permissive"],
  ["ISC", "permissive"],
  ["Zlib", "permissive"],
  ["0BSD", "permissive"],
  ["Unlicense", "public-domain dedication with a permissive fallback"],
  ["BSL-1.0", "permissive"],
  [
    "Unicode-3.0",
    "permissive licence of the Unicode data tables the ICU4X and regex crates compile in",
  ],
  [
    "CDLA-Permissive-2.0",
    "permissive data licence of Mozilla's root certificates in webpki-roots",
  ],
  [
    "MPL-2.0",
    "file-level copyleft: the covered files' source must stay available, which crates.io does for the unmodified crate; linking it into a larger work is allowed",
  ],
]);

/** Licences that are never accepted: each one is a finding for the manager. */
const COPYLEFT = /^(?:A?GPL|LGPL)/;

/** For an `OR`, the first of these whose text the crate ships is taken. */
const PREFERENCE = [
  "MIT",
  "Apache-2.0",
  "Apache-2.0 WITH LLVM-exception",
  "Zlib",
  "ISC",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "0BSD",
  "BSL-1.0",
  "Unlicense",
];

/** Standard texts in scripts/third-party-notices/, for crates that ship none. */
const STANDARD_TEXTS = new Map([
  ["Apache-2.0", "Apache-2.0.txt"],
  ["MIT", "MIT.txt"],
]);

const APACHE_NO_FILE =
  "its package ships no licence file; Apache-2.0 is one of its licences, and its standard text names no copyright holder";

/**
 * Crates whose packages ship no licence text, settled by hand. `take` is the licence taken;
 * the text is the standard one, or `from` another package of the same repository and
 * release. `copyright` lines were read in the crate's own sources. An entry for a crate that
 * is not linked, or that ships a text after all, fails the script.
 *
 * @type {Map<string, { take: string, reason: string, from?: string, copyright?: string[] }>}
 */
export const SETTLED = new Map([
  ...[
    "accesskit",
    "accesskit_consumer",
    "accesskit_macos",
    "dispatch2",
    "lyon",
    "lyon_algorithms",
    "lyon_geom",
    "lyon_path",
    "lyon_tessellation",
    "objc2-app-kit 0.3.2",
    "objc2-core-foundation",
    "objc2-core-graphics",
    "objc2-core-text",
    "objc2-core-video",
    "objc2-metal",
    "objc2-quartz-core",
    "objc2-security",
    "objc2-uniform-type-identifiers",
    "objc2-user-notifications",
    "pathfinder_geometry",
    "pathfinder_simd",
    "profiling",
    "svg_fmt",
    "zune-inflate",
  ].map((key) => [key, { take: "Apache-2.0", reason: APACHE_NO_FILE }]),
  [
    "stacksafe",
    {
      take: "Apache-2.0",
      reason:
        "its package ships no licence file; Apache-2.0 is its licence, and its sources' headers name the holder",
      copyright: ["Copyright 2025 FastLabs Developers"],
    },
  ],
  ...["rquickjs-core", "rquickjs-sys"].map((key) => [
    key,
    {
      take: "MIT",
      from: "rquickjs",
      reason:
        "its package ships no licence file; rquickjs of the same repository and release ships the MIT text with its holders",
    },
  ]),
  ...[
    "block2",
    "objc-sys",
    "objc2",
    "objc2-app-kit 0.2.2",
    "objc2-encode",
    "objc2-foundation",
    "seahash",
    "taffy",
  ].map((key) => [
    key,
    {
      take: "MIT",
      reason:
        "its package ships no licence file and its sources carry no copyright line; MIT is its only licence, so the standard MIT terms are given with the authors its Cargo.toml names (no holder where it names none)",
    },
  ]),
]);

/**
 * Licence files below a crate's top directory: each is put in the notices, or left out for
 * the reason given. A file found that is in neither list fails the script, so vendored code
 * a new release adds is looked at.
 *
 * @type {Map<string, { include?: Array<{ path: string, note: string, from?: string, to?: string }>, exclude?: Map<string, string> }>}
 */
export const VENDORED = new Map([
  [
    "ring",
    {
      include: [
        {
          path: "src/polyfill/once_cell/LICENSE-MIT",
          note: "code ring took from once_cell (MIT OR Apache-2.0; MIT taken)",
        },
        {
          path: "third_party/fiat/LICENSE",
          note: "fiat-crypto's generated field arithmetic",
        },
      ],
      exclude: new Map([
        [
          "src/polyfill/once_cell/LICENSE-APACHE",
          "the other licence of once_cell's code; MIT is taken",
        ],
      ]),
    },
  ],
  [
    "rquickjs-sys",
    {
      include: [
        {
          path: "quickjs/LICENSE",
          note: "QuickJS-NG, the engine the crate compiles (quickjs.c, libregexp.c, libunicode.c, dtoa.c)",
        },
        {
          path: "quickjs/libunicode-table.h",
          note: "the Unicode tables QuickJS-NG compiles in, generated from Unicode data",
          from: "UNICODE LICENSE V3",
          to: "*/",
        },
      ],
      exclude: new Map([
        [
          "vendor/wasi-libc/NOTICE.md",
          "wasi-libc is built only for wasm targets, never for macOS",
        ],
      ]),
    },
  ],
  [
    "regex-syntax",
    {
      include: [
        {
          path: "src/unicode_tables/LICENSE-UNICODE",
          note: "the Unicode tables the crate compiles in",
        },
      ],
    },
  ],
  [
    "rustybuzz",
    {
      include: [
        {
          path: "scripts/ms-use/COPYING",
          note: "Microsoft's Universal Shaping Engine data its generated tables include",
        },
      ],
    },
  ],
  [
    "tracing-core",
    {
      exclude: new Map([
        [
          "src/spin/LICENSE",
          "the vendored spin is compiled only without the std feature, which the runner turns on",
        ],
      ]),
    },
  ],
  [
    "refineable",
    {
      exclude: new Map([
        [
          "derive_refineable/LICENSE-APACHE",
          "the derive_refineable proc-macro crate kept in refineable's folder, which runs at compile time and is not linked",
        ],
      ]),
    },
  ],
  [
    "fontdb",
    { exclude: new Map([["tests/fonts/LICENSE.txt", "a test font"]]) },
  ],
  ["tiff", { exclude: new Map([["tests/COPYRIGHT", "test images"]]) }],
  [
    "zed-font-kit",
    {
      exclude: new Map([
        ["resources/tests/eb-garamond/COPYING", "a test font"],
        ["resources/tests/times-roman-pcf/COPYING", "a test font"],
      ]),
    },
  ],
]);

/** JavaScript an app's bundle carries, by the package that brings it in. */
const BUNDLED_JS = [
  { from: "packages/dekto", name: "react" },
  { from: "packages/dekto", name: "react-reconciler" },
  { from: "packages/dekto", name: "react-reconciler", dependency: "scheduler" },
];

/** JavaScript dekto-cli ships but no app carries. */
const CLI_JS = [{ from: "packages/dekto-cli", name: "react-refresh" }];

// LICENSE, LICENSE-MIT, COPYING.txt, NOTICE.md and the like; not copying.rs.
const LICENCE_FILE =
  /^(?:licen[cs]e|copying|copyright|notice|unlicense)(?:[-_][\w.-]*?)?(?:\.(?:txt|md|markdown|rst))?$/i;

// ---------------------------------------------------------------------------
// Licence expressions.

/** A licence expression's tree: an id, or `AND`/`OR` of parts. */
/** @typedef {{ id: string } | { op: "AND" | "OR", parts: Expression[] }} Expression */

/**
 * Parses an SPDX expression; `/` is read as `OR`, as old Cargo.toml files mean it.
 *
 * @param {string} text
 * @returns {Expression}
 */
export function parseExpression(text) {
  const tokens = text
    .replaceAll("/", " OR ")
    .replaceAll("(", " ( ")
    .replaceAll(")", " ) ")
    .split(/\s+/)
    .filter((token) => token !== "");
  let at = 0;
  const fail = (why) => {
    throw new Error(`cannot read the licence expression "${text}": ${why}`);
  };
  const atom = () => {
    const token = tokens[at++];
    if (token === undefined) fail("it ends early");
    if (token === "(") {
      const inner = either();
      if (tokens[at++] !== ")") fail("a bracket is not closed");
      return inner;
    }
    if (token === ")" || token === "AND" || token === "OR" || token === "WITH")
      fail(`${token} where a licence should be`);
    if (tokens[at] === "WITH") {
      const exception = tokens[at + 1];
      if (exception === undefined) fail("WITH names no exception");
      at += 2;
      return { id: `${token} WITH ${exception}` };
    }
    return { id: token };
  };
  const list = (op, next) => {
    const parts = [next()];
    while (tokens[at] === op) {
      at++;
      parts.push(next());
    }
    return parts.length === 1 ? parts[0] : { op, parts };
  };
  const both = () => list("AND", atom);
  const either = () => list("OR", both);
  const tree = either();
  if (at !== tokens.length) fail(`"${tokens[at]}" after the end`);
  return tree;
}

/**
 * The licences taken from `expression`: all parts of an `AND`, and of an `OR` the first
 * allowed alternative, by {@link PREFERENCE}, whose text the crate ships, else the first
 * allowed one. Returns the ids, or the reason none can be taken.
 *
 * @param {Expression} expression
 * @param {(id: string) => boolean} ships
 * @returns {{ taken: string[] } | { refused: string }}
 */
export function chooseLicences(expression, ships) {
  if ("id" in expression) {
    if (COPYLEFT.test(expression.id))
      return {
        refused: `${expression.id} is copyleft and not accepted: a finding for the manager`,
      };
    if (!ALLOWED.has(expression.id))
      return {
        refused: `${expression.id} is not in the allowlist in scripts/third-party-notices.mjs`,
      };
    return { taken: [expression.id] };
  }
  const chosen = expression.parts.map((part) => chooseLicences(part, ships));
  if (expression.op === "AND") {
    const refused = chosen.find((choice) => "refused" in choice);
    if (refused !== undefined) return refused;
    return { taken: chosen.flatMap((choice) => choice.taken) };
  }
  const allowed = chosen.filter((choice) => "taken" in choice);
  if (allowed.length === 0)
    return {
      refused: chosen.map((choice) => choice.refused).join("; and "),
    };
  const rank = (choice) => {
    const shipped = choice.taken.every(ships) ? 0 : 1;
    const preference = Math.max(
      ...choice.taken.map((id) => {
        const index = PREFERENCE.indexOf(id);
        return index < 0 ? PREFERENCE.length : index;
      }),
    );
    return shipped * (PREFERENCE.length + 1) + preference;
  };
  const best = allowed.reduce((left, right) =>
    rank(right) < rank(left) ? right : left,
  );
  return best;
}

/** The family a licence text belongs to, which a licence id is matched against. */
function family(id) {
  if (id.startsWith("Apache-2.0")) return "Apache-2.0";
  if (id.startsWith("BSD-")) return "BSD";
  if (id.startsWith("Unicode")) return "Unicode";
  return id;
}

/**
 * What a licence file is, by its name and then its text: a licence family, `NOTICE`, or
 * `unknown`, which is always kept.
 *
 * @param {string} name
 * @param {string} text
 */
export function classifyText(name, text) {
  const lower = name.toLowerCase();
  if (lower.startsWith("notice")) return "NOTICE";
  if (/mit/.test(lower)) return "MIT";
  if (/apache/.test(lower)) return "Apache-2.0";
  if (/zlib/.test(lower)) return "Zlib";
  if (/unicode/.test(lower)) return "Unicode";
  if (/bsd/.test(lower)) return "BSD";
  if (/^unlicense/.test(lower)) return "Unlicense";
  if (/boost|bsl/.test(lower)) return "BSL-1.0";
  // The marker that comes first wins: a file that gives one licence often quotes or names
  // another further down (libm's MIT file carries musl's and Apache's texts after it).
  let kind = "unknown";
  let first = Number.POSITIVE_INFINITY;
  for (const [marker, id] of TEXT_MARKERS) {
    const at = text.search(marker);
    if (at >= 0 && at < first) {
      first = at;
      kind = id;
    }
  }
  return kind;
}

/** What marks each licence's text. */
const TEXT_MARKERS = [
  [/\bApache License\b[\s\S]{0,80}Version 2\.0/, "Apache-2.0"],
  [/COPYRIGHT AND PERMISSION NOTICE/, "Unicode"],
  [/Permission is hereby granted, free of charge/, "MIT"],
  [/Redistribution and use in source and binary forms/, "BSD"],
  [/Permission to use, copy, modify, and\/or distribute/, "ISC"],
  [/This software is provided 'as-is'/, "Zlib"],
  [/This is free and unencumbered software/, "Unlicense"],
  [/Mozilla Public License/, "MPL-2.0"],
  [/Boost Software License/, "BSL-1.0"],
  [/Community Data License Agreement/, "CDLA-Permissive-2.0"],
];

const PLACEHOLDER =
  /\[yyyy\]|\{yyyy\}|<year>|\[name of copyright owner\]|\{name of copyright owner\}/i;
const COPYRIGHT_LINE =
  /^\s*(?:Copyright\s+(?:\(c\)|\(C\)|©|\d|\p{Lu})|©|\(c\)\s*\d)/u;

/**
 * Splits a licence text into its copyright lines and the rest, its body, so that texts
 * which differ only in their holders are printed once.
 *
 * @param {string} text
 */
export function splitCopyright(text) {
  const copyright = [];
  const body = [];
  for (const line of text.replaceAll("\r\n", "\n").split("\n")) {
    if (COPYRIGHT_LINE.test(line) && !PLACEHOLDER.test(line))
      copyright.push(line.trim());
    else body.push(line.replace(/\s+$/, ""));
  }
  while (body.length > 0 && body[0] === "") body.shift();
  while (body.length > 0 && body.at(-1) === "") body.pop();
  return { copyright, body: body.join("\n") };
}

/** The body with whitespace collapsed, which identical texts share. */
function bodyKey(body) {
  return body.replace(/\s+/g, " ").trim();
}

// ---------------------------------------------------------------------------
// Notices.

/**
 * A package whose notices are collected: its files are read through `read(relativePath)`
 * and listed through `list()`, which yields every file's path relative to its top.
 *
 * @typedef {{
 *   name: string,
 *   version: string,
 *   license: string | null,
 *   authors: string[],
 *   source: string,
 *   workspace: boolean,
 *   list: () => string[],
 *   read: (path: string) => string,
 * }} Package
 */

/** A licence text one package ships, as printed. */
/** @typedef {{ owner: string, file: string, note?: string, kind: string, copyright: string[], body: string }} Text */

/**
 * Collects the texts of one package, or an error naming it.
 *
 * @param {Package} pkg
 * @param {{ settled: typeof SETTLED, vendored: typeof VENDORED, standard: (id: string) => string, packages: Map<string, Package> }} rules
 * @returns {{ row: { name: string, version: string, license: string, taken: string, how: string }, texts: Text[], errors: string[] }}
 */
export function packageNotices(pkg, rules) {
  const owner = `${pkg.name} ${pkg.version}`;
  const errors = [];
  const files = pkg.list();
  const top = files.filter(
    (path) => !path.includes("/") && LICENCE_FILE.test(path),
  );
  const found = top.map((file) => {
    const text = pkg.read(file);
    return { file, text, kind: classifyText(file, text) };
  });
  const settled =
    rules.settled.get(`${pkg.name} ${pkg.version}`) ??
    rules.settled.get(pkg.name);
  const row = {
    name: pkg.name,
    version: pkg.version,
    license: pkg.license ?? "(none stated)",
    taken: "",
    how: "",
  };
  if (pkg.license === null) {
    errors.push(`${owner}: its Cargo.toml states no licence`);
    return { row, texts: [], errors };
  }
  let expression;
  try {
    expression = parseExpression(pkg.license);
  } catch (error) {
    errors.push(`${owner}: ${error instanceof Error ? error.message : error}`);
    return { row, texts: [], errors };
  }
  const families = new Set(found.map(({ kind }) => kind));
  const choice = chooseLicences(expression, (id) => families.has(family(id)));
  if ("refused" in choice) {
    errors.push(`${owner} (${pkg.license}): ${choice.refused}`);
    return { row, texts: [], errors };
  }
  const takenFamilies = new Set(choice.taken.map(family));
  row.taken = choice.taken.join(" AND ");
  const texts = [];
  for (const { file, text, kind } of found) {
    const keep =
      kind === "NOTICE" || kind === "unknown" || takenFamilies.has(kind);
    if (!keep) continue;
    texts.push({ owner, file, kind, ...splitCopyright(text) });
  }
  const licenceTexts = texts.filter(({ kind }) => kind !== "NOTICE");
  if (settled !== undefined) {
    if (licenceTexts.length > 0) {
      errors.push(
        `${owner}: settled by hand in scripts/third-party-notices.mjs, but it ships ${licenceTexts.map(({ file }) => file).join(", ")}; remove its entry`,
      );
      return { row, texts, errors };
    }
    const offered = chooseLicences(expression, (id) => id === settled.take);
    if (!("taken" in offered) || offered.taken.join(" AND ") !== settled.take) {
      errors.push(
        `${owner}: settled by hand as ${settled.take}, which its licence ${pkg.license} does not offer`,
      );
      return { row, texts, errors };
    }
    row.taken = settled.take;
    row.how = `settled by hand: ${settled.reason}`;
    if (settled.from !== undefined) {
      const donor = rules.packages.get(`${settled.from} ${pkg.version}`);
      const donorFile = donor?.list().find((path) => LICENCE_FILE.test(path));
      if (donor === undefined || donorFile === undefined) {
        errors.push(
          `${owner}: settled with the text of ${settled.from} ${pkg.version}, which is not linked or ships no licence file`,
        );
        return { row, texts, errors };
      }
      texts.push({
        owner,
        file: `${donorFile} of ${settled.from} ${pkg.version}`,
        kind: settled.take,
        ...splitCopyright(donor.read(donorFile)),
      });
    } else {
      const named =
        settled.copyright ??
        (settled.take === "MIT"
          ? [
              pkg.authors.length === 0
                ? "(its Cargo.toml names no author and its package no copyright holder)"
                : `Authors named in its Cargo.toml: ${pkg.authors.map((author) => author.replace(/\s*<[^>]*>/, "")).join(", ")}`,
            ]
          : []);
      texts.push({
        owner,
        file: `the standard ${settled.take} text`,
        kind: settled.take,
        copyright: named,
        body: splitCopyright(rules.standard(settled.take)).body,
      });
    }
  } else {
    for (const id of choice.taken)
      if (!licenceTexts.some(({ kind }) => kind === family(id)))
        errors.push(
          `${owner}: takes ${id} (${pkg.license}), but its package ships no ${id} text; settle it by hand in SETTLED with a reason`,
        );
    if (hasOr(expression)) row.how = `${pkg.license}: ${row.taken} taken`;
  }
  const nested = files.filter(
    (path) =>
      path.includes("/") && LICENCE_FILE.test(path.split("/").at(-1) ?? ""),
  );
  const vendored = rules.vendored.get(pkg.name);
  for (const path of nested) {
    const included = vendored?.include?.find((entry) => entry.path === path);
    if (included !== undefined) {
      texts.push(vendoredText(pkg, owner, included));
      continue;
    }
    if (vendored?.exclude?.has(path)) continue;
    errors.push(
      `${owner}: ${path} is a licence file inside the crate; list it in VENDORED as included or left out, with a reason`,
    );
  }
  for (const entry of vendored?.include ?? []) {
    if (nested.includes(entry.path)) continue;
    // An excerpt may come from a source file, which is not named like a licence.
    if (entry.from !== undefined && files.includes(entry.path))
      texts.push(vendoredText(pkg, owner, entry));
    else
      errors.push(
        `${owner}: VENDORED names ${entry.path}, which the package does not have`,
      );
  }
  return { row, texts, errors };
}

function hasOr(expression) {
  return (
    "parts" in expression &&
    (expression.op === "OR" || expression.parts.some(hasOr))
  );
}

/** A vendored notice: the whole file, or the part between `from` and `to`. */
function vendoredText(pkg, owner, entry) {
  let text = pkg.read(entry.path);
  if (entry.from !== undefined) {
    const start = text.indexOf(entry.from);
    const end = entry.to === undefined ? -1 : text.indexOf(entry.to, start);
    if (start < 0 || end < 0)
      throw new Error(
        `${owner}: ${entry.path} no longer holds "${entry.from}"`,
      );
    text = text.slice(start, end);
  }
  return {
    owner,
    file: entry.path,
    note: entry.note,
    kind: classifyText(entry.path.split("/").at(-1) ?? "", text),
    ...splitCopyright(text),
  };
}

/**
 * The whole notices file, or the errors that stop it.
 *
 * @param {{ crates: Package[], bundled: Package[], cli: Package[], standard: (id: string) => string, settled?: typeof SETTLED, vendored?: typeof VENDORED }} input
 * @returns {{ text: string, errors: string[], counts: Map<string, number> }}
 */
export function buildNotices({
  crates,
  bundled,
  cli,
  standard,
  settled = SETTLED,
  vendored = VENDORED,
}) {
  const errors = [];
  const packages = new Map(
    crates.map((pkg) => [`${pkg.name} ${pkg.version}`, pkg]),
  );
  const rules = { settled, vendored, standard, packages };
  const own = crates.filter((pkg) => pkg.workspace);
  const third = crates.filter((pkg) => !pkg.workspace);
  const sections = [
    { title: "Rust crates the runner links", list: third },
    { title: "JavaScript an app's bundle carries", list: bundled },
    {
      title: "JavaScript dekto-cli ships for dekto dev (not in an app)",
      list: cli,
    },
  ];
  const groups = new Map();
  const counts = new Map();
  const tables = [];
  const used = new Set();
  for (const section of sections) {
    const rows = [];
    for (const pkg of [...section.list].sort(byNameVersion)) {
      let result;
      try {
        result = packageNotices(pkg, rules);
      } catch (error) {
        errors.push(error instanceof Error ? error.message : `${error}`);
        continue;
      }
      errors.push(...result.errors);
      rows.push(result.row);
      counts.set(result.row.taken, (counts.get(result.row.taken) ?? 0) + 1);
      for (const key of [`${pkg.name} ${pkg.version}`, pkg.name])
        if (settled.has(key)) used.add(key);
      for (const text of result.texts) {
        const key = `${text.kind}\n${bodyKey(text.body)}`;
        const group = groups.get(key) ?? {
          kind: text.kind,
          body: text.body,
          members: [],
        };
        group.members.push(text);
        groups.set(key, group);
      }
    }
    tables.push({ title: section.title, rows });
  }
  for (const key of settled.keys())
    if (!used.has(key))
      errors.push(
        `SETTLED in scripts/third-party-notices.mjs names ${key}, which the runner does not link; remove its entry`,
      );
  const ordered = [...groups.values()].sort(
    (left, right) =>
      left.kind.localeCompare(right.kind) ||
      right.members.length - left.members.length ||
      memberLabel(left.members[0]).localeCompare(memberLabel(right.members[0])),
  );
  const lines = [
    "Third-party notices",
    "",
    `The Dekto runner (${RUNNER_CRATE}, release build for ${RUNNER_TARGET}) and the apps`,
    "dekto package makes from it contain the third-party code listed here. Each licence text",
    "is given once, after the packages it covers and their copyright lines.",
    "",
    "Written by scripts/third-party-notices.mjs from Cargo.lock (cargo tree: normal",
    "dependencies with the runner's features, no build-only, dev or proc-macro crates) and",
    "from the licence files the packages themselves ship. pnpm check fails when it no",
    "longer matches. It states what the packages say; it is not legal advice.",
    "",
    "Dekto's own crates (Apache-2.0, the LICENSE file of the Dekto repository):",
    ...wrap(
      own
        .map((pkg) => pkg.name)
        .sort()
        .join(", "),
      "  ",
    ),
    "",
    "The runner also links the Rust standard library (MIT OR Apache-2.0, Copyright The",
    "Rust Project Developers), which ships with the Rust toolchain; its own dependencies",
    "are not listed here.",
  ];
  for (const table of tables) {
    lines.push("", "=".repeat(78), table.title, "=".repeat(78), "");
    for (const row of table.rows) {
      lines.push(
        `${row.name} ${row.version}: ${row.taken}${row.license === row.taken ? "" : ` (stated: ${row.license})`}`,
      );
      if (row.how.startsWith("settled")) lines.push(...wrap(row.how, "    "));
      // MPL-2.0, 3.2(a): who gets the binary is told where the source is.
      if (row.taken.includes("MPL-2.0"))
        lines.push(
          "    used unmodified; its source, under the same licence:",
          `    https://crates.io/crates/${row.name}/${row.version}`,
        );
    }
  }
  lines.push("", "=".repeat(78), "Licence texts", "=".repeat(78));
  ordered.forEach((group, index) => {
    lines.push("", "-".repeat(78), `Text ${index + 1} (${group.kind}), for:`);
    for (const member of [...group.members].sort((left, right) =>
      memberLabel(left).localeCompare(memberLabel(right)),
    )) {
      lines.push(`  ${memberLabel(member)}`);
      if (member.note !== undefined) lines.push(...wrap(member.note, "      "));
      for (const line of member.copyright) lines.push(`      ${line}`);
    }
    lines.push("-".repeat(78), "", group.body);
  });
  return { text: `${lines.join("\n")}\n`, errors, counts };
}

function memberLabel(member) {
  return `${member.owner}: ${member.file}`;
}

function byNameVersion(left, right) {
  return (
    left.name.localeCompare(right.name) ||
    left.version.localeCompare(right.version, "en", { numeric: true })
  );
}

function wrap(text, indent, width = 78) {
  const out = [];
  let line = indent;
  for (const word of text.split(" ")) {
    if (line.length + word.length + 1 > width && line.trim() !== "") {
      out.push(line.trimEnd());
      line = indent;
    }
    line += `${line.trim() === "" ? "" : " "}${word}`;
  }
  if (line.trim() !== "") out.push(line.trimEnd());
  return out;
}

// ---------------------------------------------------------------------------
// Reading the repository.

/** Every file below `directory`, relative to it, sorted; `target` and `.git` skipped. */
function filesBelow(directory) {
  const out = [];
  const walk = (path) => {
    for (const entry of readdirSync(join(directory, path), {
      withFileTypes: true,
    })) {
      const child = path === "" ? entry.name : `${path}/${entry.name}`;
      if (entry.isDirectory()) {
        if (entry.name !== "target" && entry.name !== ".git") walk(child);
      } else out.push(child);
    }
  };
  walk("");
  return out.sort();
}

function onDisk(directory, fields) {
  let files;
  return {
    list: () => {
      files ??= filesBelow(directory);
      return files;
    },
    ...fields,
    read: (path) => readFileSync(join(directory, path), "utf8"),
  };
}

/** Runs cargo offline and locked: the check must need no network and change no lock. */
function cargo(args) {
  return execFileSync("cargo", [...args, "--offline", "--locked"], {
    cwd: ROOT,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
  });
}

/** The crates the release runner links, as `cargo tree` resolves them, with their sources. */
export function linkedCrates() {
  const tree = cargo([
    "tree",
    "-p",
    RUNNER_CRATE,
    "--target",
    RUNNER_TARGET,
    "-e",
    "normal,no-proc-macro",
    "--prefix",
    "none",
    "--no-dedupe",
    "-f",
    "{p}",
  ]);
  const wanted = new Set(
    tree
      .split("\n")
      .map((line) => line.replace(/ \(\*\)$/, "").trim())
      .filter((line) => line !== "")
      .map((line) => line.split(" ").slice(0, 2).join(" ")),
  );
  const metadata = JSON.parse(
    cargo([
      "metadata",
      "--format-version",
      "1",
      "--filter-platform",
      RUNNER_TARGET,
    ]),
  );
  const crates = [];
  const seen = new Set();
  for (const pkg of metadata.packages) {
    const key = `${pkg.name} v${pkg.version}`;
    if (!wanted.has(key)) continue;
    if (seen.has(key))
      throw new Error(
        `${key} comes from two sources; tell them apart in scripts/third-party-notices.mjs`,
      );
    seen.add(key);
    crates.push(
      onDisk(dirname(pkg.manifest_path), {
        name: pkg.name,
        version: pkg.version,
        license: pkg.license ?? null,
        authors: pkg.authors ?? [],
        source: pkg.source ?? "",
        workspace: pkg.source === null || pkg.source === undefined,
      }),
    );
  }
  for (const key of wanted)
    if (!seen.has(key))
      throw new Error(
        `cargo metadata does not list ${key}, which cargo tree does`,
      );
  return crates;
}

/** A JavaScript package as the workspace resolves it. */
function jsPackage({ from, name, dependency }) {
  const fromPackage = join(ROOT, from, "package.json");
  const first = createRequire(fromPackage).resolve(`${name}/package.json`);
  const manifest =
    dependency === undefined
      ? first
      : createRequire(first).resolve(`${dependency}/package.json`);
  const json = JSON.parse(readFileSync(manifest, "utf8"));
  const directory = dirname(manifest);
  return onDisk(directory, {
    name: json.name,
    version: json.version,
    license: typeof json.license === "string" ? json.license : null,
    authors: [],
    source: "npm",
    workspace: false,
    // Only the top: a JS package's nested folders hold no vendored licences of its own.
    list: () => readdirSync(directory).sort(),
  });
}

function uniqueJs(specs) {
  const out = new Map();
  for (const spec of specs) {
    const pkg = jsPackage(spec);
    out.set(`${pkg.name} ${pkg.version}`, pkg);
  }
  return [...out.values()];
}

function standardText(id) {
  const file = STANDARD_TEXTS.get(id);
  if (file === undefined)
    throw new Error(
      `no standard text for ${id} in scripts/third-party-notices/`,
    );
  return readFileSync(join(ROOT, "scripts/third-party-notices", file), "utf8");
}

/** The notices file as it should be now, from this checkout. */
export function currentNotices() {
  return buildNotices({
    crates: linkedCrates(),
    bundled: uniqueJs(BUNDLED_JS),
    cli: uniqueJs(CLI_JS),
    standard: standardText,
  });
}

/**
 * The first line where `committed` and `expected` differ, or `null` if they are the same.
 *
 * @param {string} committed
 * @param {string} expected
 */
export function firstDifference(committed, expected) {
  if (committed === expected) return null;
  const left = committed.split("\n");
  const right = expected.split("\n");
  for (let line = 0; line < Math.max(left.length, right.length); line++)
    if (left[line] !== right[line])
      return {
        line: line + 1,
        committed: left[line] ?? "(end of file)",
        expected: right[line] ?? "(end of file)",
      };
  return null;
}

function main() {
  const check = process.argv.includes("--check");
  const { text, errors, counts } = currentNotices();
  if (errors.length > 0) {
    for (const error of errors) console.error(`third-party-notices: ${error}`);
    process.exitCode = 1;
    return;
  }
  const path = join(ROOT, NOTICES_FILE);
  if (check) {
    const committed = existsSync(path) ? readFileSync(path, "utf8") : "";
    const difference = firstDifference(committed, text);
    if (difference !== null) {
      console.error(
        `third-party-notices: ${NOTICES_FILE} does not match Cargo.lock and the bundled packages (line ${difference.line}: has "${difference.committed}", should be "${difference.expected}"); run node scripts/third-party-notices.mjs and commit the file`,
      );
      process.exitCode = 1;
      return;
    }
    console.log(
      `${NOTICES_FILE} matches (${[...counts.values()].reduce((a, b) => a + b, 0)} packages).`,
    );
    return;
  }
  writeFileSync(path, text);
  console.log(
    `Wrote ${relative(ROOT, path)}: ${Buffer.byteLength(text)} bytes.`,
  );
  for (const [id, count] of [...counts].sort(
    (a, b) => b[1] - a[1] || a[0].localeCompare(b[0]),
  ))
    console.log(`  ${count}\t${id}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
