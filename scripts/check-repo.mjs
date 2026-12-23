import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { join, posix } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

// Repository rules that no compiler or linter enforces: docs agree with the code,
// the two engine crates stay the only ones naming their engine (AGENTS.md
// invariants 4 and 5) and dekto-gpui's list math names neither, only dekto-updates
// and dekto-net name an HTTP or TLS crate, dekto-module depends on no engine, GPUI or
// dekto-core crate, dekto-net on no UI or JS crate, dekto-storage on none of those nor
// an HTTP crate, dekto-fs on no dekto, UI, JS or HTTP crate and dekto-thread on
// nothing but std (AGENTS.md Layout), large files may
// only shrink, dekto-gpui's production files gain no test hooks (`#[cfg(test)]`
// attributes and `test_count!` call sites, each count under its own ceiling),
// every integration test crate root is `#![cfg(test)]`, fixtures state no protocol
// version, and copied test helpers stay visible. Every check is a pure function over
// a `Repo`, so the tests can feed it small in-memory trees.

/**
 * @typedef {{ paths: string[], read: (path: string) => string }} Repo
 * @typedef {{ cfgTest: number, testCount: number }} HookCeilings
 * @typedef {{
 *   fileSize: Record<string, number>,
 *   duplicates: string[],
 *   notStageIds: string[],
 *   layoutPending: string[],
 *   gpuiTestHooks: HookCeilings,
 * }} Allowlist
 * @typedef {{ name: string, errors: string[], notices: string[], summary: string }} CheckResult
 */

/** Source files over this many lines fail unless the allowlist carries them. */
export const FILE_SIZE_LIMIT = 2000;

/** A helper copied into this many test files is reported as a duplicate. */
export const DUPLICATE_FILE_COUNT = 3;

// Every duplicate group not listed in the allowlist's `duplicates` fails the check. The
// listed ones are copies that would need a cross-crate test API to share.
export const DUPLICATES_FAIL = true;

const PROTOCOL_CONSTANT_FILE = "crates/dekto-core/src/lib.rs";
const PROTOCOL_DOC = "docs/protocol.md";
const AGENTS_FILE = "AGENTS.md";

// A stage ID is an upper-case word followed by one or more hyphenated upper-case
// or numeric parts, the last of which may end in one lower-case letter. The
// allowlist names the look-alikes (encodings, date formats).
// Unicode classes rather than letter ranges keep this source from matching itself.
const STAGE_ID =
  /(?<![\p{L}\p{N}_-])(\p{Lu}[\p{Lu}\p{N}]*(?:-[\p{Lu}\p{N}]+\p{Ll}?)+)(?![\p{L}\p{N}_-])/gu;

// Line numbers into Dekto's own sources rot on every edit; the pinned Zed checkout
// and registry crates never change, so citations into them stay allowed.
const DEKTO_LINE_CITATION =
  /(?<![\w./-])((?:crates\/)?dekto-[\w-]+\/[\w./-]*\.(?:rs|toml)|(?:packages|examples)\/[\w-]+\/[\w./-]*\.(?:ts|tsx|mts|mjs|js)|(?:scripts|testbench)\/[\w./-]*\.(?:mjs|mts|js|ts|tsx)):(\d+)/g;

const SIZE_CHECKED = /\.(?:rs|ts|tsx)$/;
const CODE_FILE = /\.(?:rs|ts|tsx|mts|cts|mjs|cjs|js|toml)$/;
// Rust test code lives in `tests.rs`, `<topic>_tests.rs` and `tests/` (docs/gpui/README.md
// "Test layout"); `test_support/` holds the harnesses those tests share.
const TEST_FILE =
  /(?:^|\/)tests(?:\/|\.rs$)|_tests\.rs$|(?:^|\/)test_support\/|\.test(?:-helper)?\.[cm]?[jt]sx?$/;
const SKIPPED_DIRS = new Set([".git", "node_modules", "dist", "target"]);

/** Lines as an editor numbers them; equals `wc -l` for files that end in a newline. */
export function lineCount(text) {
  if (text.length === 0) return 0;
  let count = 0;
  for (
    let index = text.indexOf("\n");
    index !== -1;
    index = text.indexOf("\n", index + 1)
  )
    count++;
  return text.endsWith("\n") ? count : count + 1;
}

function lineAt(text, offset) {
  let line = 1;
  for (
    let index = text.indexOf("\n");
    index !== -1 && index < offset;
    index = text.indexOf("\n", index + 1)
  ) {
    line++;
  }
  return line;
}

function isSkipped(path) {
  return path.split("/").some((segment) => SKIPPED_DIRS.has(segment));
}

function markdownFiles(repo) {
  return repo.paths.filter((path) => path.endsWith(".md") && !isSkipped(path));
}

function codeFiles(repo) {
  return repo.paths.filter(
    (path) =>
      CODE_FILE.test(path) && !isSkipped(path) && !path.startsWith("fixtures/"),
  );
}

/** Markdown lines outside fenced code blocks, numbered from 1. */
function proseLines(text) {
  const lines = [];
  let fenced = false;
  text.split("\n").forEach((line, index) => {
    if (/^\s*(?:```|~~~)/.test(line)) {
      fenced = !fenced;
      return;
    }
    if (!fenced) lines.push({ number: index + 1, text: line });
  });
  return lines;
}

function headings(text) {
  const found = [];
  for (const line of proseLines(text)) {
    const match = /^(#{1,6})\s+(.*?)\s*$/.exec(line.text);
    if (match?.[2] !== undefined) {
      found.push({
        number: line.number,
        level: match[1]?.length ?? 0,
        text: match[2],
      });
    }
  }
  return found;
}

/** GitHub's heading anchor: lower case, punctuation dropped, spaces to hyphens. */
export function slug(heading) {
  return heading
    .toLowerCase()
    .replaceAll("`", "")
    .replace(/[^\p{L}\p{N} _-]/gu, "")
    .replaceAll(" ", "-");
}

function anchorsOf(text) {
  const anchors = new Set();
  const seen = new Map();
  for (const heading of headings(text)) {
    const base = slug(heading.text);
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    anchors.add(count === 0 ? base : `${base}-${count}`);
  }
  return anchors;
}

function stageIds(text) {
  return [...text.matchAll(STAGE_ID)].map((match) => ({
    id: match[1] ?? "",
    index: match.index,
  }));
}

// ---------------------------------------------------------------------------
// Lexers: comments and code spans, so braces and IDs inside strings and comments
// are told apart from code.

/**
 * Splits Rust source into code, comment and literal spans. Handles nested block
 * comments, raw strings and char literals versus lifetimes.
 * @returns {{ kind: "code" | "comment" | "literal", start: number, end: number }[]}
 */
export function lexRust(text) {
  const spans = [];
  let codeStart = 0;
  let index = 0;
  const flush = (start) => {
    if (start > codeStart)
      spans.push({ kind: "code", start: codeStart, end: start });
  };
  const emit = (kind, start, end) => {
    flush(start);
    spans.push({ kind, start, end });
    codeStart = end;
    index = end;
  };
  while (index < text.length) {
    const char = text[index];
    const next = text[index + 1];
    if (char === "/" && next === "/") {
      const end = text.indexOf("\n", index);
      emit("comment", index, end === -1 ? text.length : end);
    } else if (char === "/" && next === "*") {
      let depth = 0;
      let cursor = index;
      while (cursor < text.length) {
        if (text.startsWith("/*", cursor)) {
          depth++;
          cursor += 2;
        } else if (text.startsWith("*/", cursor)) {
          depth--;
          cursor += 2;
          if (depth === 0) break;
        } else {
          cursor++;
        }
      }
      emit("comment", index, cursor);
    } else if (
      (char === "r" || char === "b" || char === "c") &&
      !/\w/.test(text[index - 1] ?? "")
    ) {
      const quote = rawStringQuote(text, index);
      if (quote === -1) {
        index++;
      } else {
        const close = `"${"#".repeat(quote - index - (text[index] === "r" ? 1 : 2))}`;
        const end = text.indexOf(close, quote + 1);
        emit("literal", index, end === -1 ? text.length : end + close.length);
      }
    } else if (char === '"') {
      let cursor = index + 1;
      while (cursor < text.length && text[cursor] !== '"')
        cursor += text[cursor] === "\\" ? 2 : 1;
      emit("literal", index, Math.min(cursor + 1, text.length));
    } else if (char === "'") {
      const literal =
        /^'(?:\\(?:u\{[0-9a-fA-F_]*\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/u.exec(
          text.slice(index, index + 12),
        );
      if (literal) emit("literal", index, index + literal[0].length);
      else index++;
    } else {
      index++;
    }
  }
  flush(text.length);
  return spans;
}

/** `text` with every comment and literal blanked to spaces, newlines kept, so offsets and lines still match. */
export function rustCode(text) {
  return lexRust(text)
    .map((span) => {
      const slice = text.slice(span.start, span.end);
      return span.kind === "code" ? slice : slice.replace(/[^\n]/g, " ");
    })
    .join("");
}

/** The offset of a raw string's opening quote when `r"`, `r#"`, `br"` or `cr"` starts at `index`, else -1. */
function rawStringQuote(text, index) {
  let cursor = index;
  if (text[cursor] === "b" || text[cursor] === "c") cursor++;
  if (text[cursor] !== "r") return -1;
  cursor++;
  while (text[cursor] === "#") cursor++;
  return text[cursor] === '"' ? cursor : -1;
}

// A slash after one of these tokens is division; anywhere else it starts a
// regular expression literal.
const DIVISION_FOLLOWS = new Set([
  ts.SyntaxKind.Identifier,
  ts.SyntaxKind.NumericLiteral,
  ts.SyntaxKind.BigIntLiteral,
  ts.SyntaxKind.StringLiteral,
  ts.SyntaxKind.RegularExpressionLiteral,
  ts.SyntaxKind.NoSubstitutionTemplateLiteral,
  ts.SyntaxKind.TemplateTail,
  ts.SyntaxKind.CloseParenToken,
  ts.SyntaxKind.CloseBracketToken,
  ts.SyntaxKind.CloseBraceToken,
  ts.SyntaxKind.ThisKeyword,
  ts.SyntaxKind.SuperKeyword,
  ts.SyntaxKind.TrueKeyword,
  ts.SyntaxKind.FalseKeyword,
  ts.SyntaxKind.NullKeyword,
  ts.SyntaxKind.PlusPlusToken,
  ts.SyntaxKind.MinusMinusToken,
]);

/**
 * Tokenises TypeScript or JavaScript with the compiler's scanner, rescanning
 * template continuations and regular expressions the way the parser would.
 * JSX text is not rescanned, so an apostrophe in JSX text can hide the rest of
 * its line; that only costs recall in .tsx files.
 * @returns {{ tokens: { kind: number, text: string }[], comments: { start: number, text: string }[] }}
 */
export function lexTypeScript(text, path) {
  const scanner = ts.createScanner(
    ts.ScriptTarget.Latest,
    false,
    path.endsWith("x") ? ts.LanguageVariant.JSX : ts.LanguageVariant.Standard,
    text,
  );
  const tokens = [];
  const comments = [];
  const templateDepths = [];
  let braceDepth = 0;
  let previous = ts.SyntaxKind.Unknown;
  for (
    let kind = scanner.scan();
    kind !== ts.SyntaxKind.EndOfFileToken;
    kind = scanner.scan()
  ) {
    if (
      kind === ts.SyntaxKind.SingleLineCommentTrivia ||
      kind === ts.SyntaxKind.MultiLineCommentTrivia
    ) {
      comments.push({
        start: scanner.getTokenStart(),
        text: scanner.getTokenText(),
      });
      continue;
    }
    if (
      kind === ts.SyntaxKind.WhitespaceTrivia ||
      kind === ts.SyntaxKind.NewLineTrivia ||
      kind === ts.SyntaxKind.ShebangTrivia ||
      kind === ts.SyntaxKind.ConflictMarkerTrivia
    ) {
      continue;
    }
    let token = kind;
    if (
      (token === ts.SyntaxKind.SlashToken ||
        token === ts.SyntaxKind.SlashEqualsToken) &&
      !DIVISION_FOLLOWS.has(previous)
    ) {
      token = scanner.reScanSlashToken();
    } else if (token === ts.SyntaxKind.OpenBraceToken) {
      braceDepth++;
    } else if (token === ts.SyntaxKind.TemplateHead) {
      templateDepths.push(braceDepth);
    } else if (token === ts.SyntaxKind.CloseBraceToken) {
      if (templateDepths.at(-1) === braceDepth) {
        token = scanner.reScanTemplateToken(false);
        if (token === ts.SyntaxKind.TemplateTail) templateDepths.pop();
      } else {
        braceDepth--;
      }
    }
    tokens.push({ kind: token, text: scanner.getTokenText() });
    previous = token;
  }
  return { tokens, comments };
}

const commentCache = new WeakMap();

/** Comment text of a code file in `repo`, with the offset each comment starts at. */
function commentsIn(repo, path) {
  let byPath = commentCache.get(repo);
  if (!byPath) {
    byPath = new Map();
    commentCache.set(repo, byPath);
  }
  let comments = byPath.get(path);
  if (!comments) {
    comments = commentsOf(path, repo.read(path));
    byPath.set(path, comments);
  }
  return comments;
}

function commentsOf(path, text) {
  if (path.endsWith(".rs")) {
    return lexRust(text)
      .filter((span) => span.kind === "comment")
      .map((span) => ({
        start: span.start,
        text: text.slice(span.start, span.end),
      }));
  }
  if (path.endsWith(".toml")) {
    const comments = [];
    let offset = 0;
    for (const line of text.split("\n")) {
      const hash = tomlCommentStart(line);
      if (hash !== -1)
        comments.push({ start: offset + hash, text: line.slice(hash) });
      offset += line.length + 1;
    }
    return comments;
  }
  return lexTypeScript(text, path).comments;
}

function tomlCommentStart(line) {
  let quote = "";
  for (let index = 0; index < line.length; index++) {
    const char = line[index];
    if (quote !== "") {
      if (char === "\\" && quote === '"') index++;
      else if (char === quote) quote = "";
    } else if (char === '"' || char === "'") {
      quote = char;
    } else if (char === "#") {
      return index;
    }
  }
  return -1;
}

function stripTomlComments(text) {
  return text
    .split("\n")
    .map((line) => {
      const hash = tomlCommentStart(line);
      return hash === -1 ? line : line.slice(0, hash);
    })
    .join("\n");
}

// ---------------------------------------------------------------------------
// E3: docs agree with the code.

/** protocol.md's title and version table name `PROTOCOL_VERSION`. */
export function checkProtocolVersion(repo) {
  const result = {
    name: "protocol version",
    errors: [],
    notices: [],
    summary: "",
  };
  if (
    !repo.paths.includes(PROTOCOL_CONSTANT_FILE) ||
    !repo.paths.includes(PROTOCOL_DOC)
  ) {
    result.errors.push(
      `${PROTOCOL_DOC}: ${PROTOCOL_CONSTANT_FILE} and ${PROTOCOL_DOC} must both exist`,
    );
    return result;
  }
  const constant = /pub const PROTOCOL_VERSION: u32 = (\d+);/.exec(
    repo.read(PROTOCOL_CONSTANT_FILE),
  );
  if (!constant?.[1]) {
    result.errors.push(
      `${PROTOCOL_CONSTANT_FILE}: no \`pub const PROTOCOL_VERSION: u32 = N;\`; update scripts/check-repo.mjs if it moved`,
    );
    return result;
  }
  const version = Number(constant[1]);
  const doc = repo.read(PROTOCOL_DOC);
  const title = /^# Dekto protocol version (\d+)\s*$/.exec(
    doc.split("\n", 1)[0] ?? "",
  );
  if (Number(title?.[1]) !== version) {
    result.errors.push(
      `${PROTOCOL_DOC}:1: the title must be "# Dekto protocol version ${version}" (PROTOCOL_VERSION in ${PROTOCOL_CONSTANT_FILE})`,
    );
  }
  const rows = [];
  let inVersions = false;
  for (const line of proseLines(doc)) {
    const heading = /^(#{1,6})\s+(.*?)\s*$/.exec(line.text);
    if (heading) inVersions = heading[1] === "##" && heading[2] === "Versions";
    else if (inVersions) {
      const row = /^\|\s*(\d+)\s*\|/.exec(line.text);
      if (row) rows.push({ version: Number(row[1]), number: line.number });
    }
  }
  if (rows.length === 0) {
    result.errors.push(
      `${PROTOCOL_DOC}: no "## Versions" table with one "| N | ..." row per version`,
    );
    return result;
  }
  rows.forEach((row, index) => {
    const before = rows[index - 1];
    if (before && row.version !== before.version + 1) {
      result.errors.push(
        `${PROTOCOL_DOC}:${row.number}: version table row ${row.version} follows ${before.version}; rows must count up by one`,
      );
    }
  });
  const last = rows.at(-1);
  if (last && last.version !== version) {
    result.errors.push(
      `${PROTOCOL_DOC}:${last.number}: the version table ends at ${last.version}; add the row for PROTOCOL_VERSION ${version}`,
    );
  }
  result.summary = `PROTOCOL_VERSION ${version}; title and ${rows.length} table rows checked`;
  return result;
}

/** No Markdown file cites a Dekto source file by line number. */
export function checkLineCitations(repo) {
  const result = {
    name: "line citations",
    errors: [],
    notices: [],
    summary: "",
  };
  const files = markdownFiles(repo);
  for (const path of files) {
    for (const line of repo
      .read(path)
      .split("\n")
      .map((text, index) => ({ text, number: index + 1 }))) {
      for (const match of line.text.matchAll(DEKTO_LINE_CITATION)) {
        result.errors.push(
          `${path}:${line.number}: ${match[0]} cites Dekto code by line number; cite the symbol (\`crate::module::Item\`) instead`,
        );
      }
    }
  }
  if (files.length === 0)
    result.errors.push("no Markdown files found; is --root the repository?");
  result.summary = `${files.length} Markdown files`;
  return result;
}

/** No Markdown heading carries a stage ID; an ADR's title may name its own ID. */
export function checkHeadingStageIds(repo, allow) {
  const result = {
    name: "heading stage IDs",
    errors: [],
    notices: [],
    summary: "",
  };
  const lookalikes = new Set(allow.notStageIds);
  let count = 0;
  for (const path of markdownFiles(repo)) {
    const adr = /^docs\/decisions\/([^/]+)\.md$/.exec(path)?.[1];
    for (const heading of headings(repo.read(path))) {
      count++;
      for (const { id } of stageIds(heading.text)) {
        if (lookalikes.has(id)) continue;
        if (adr === id && heading.level === 1) continue;
        result.errors.push(
          `${path}:${heading.number}: heading names stage ID ${id}; describe the topic and move the ID into the text (or an ADR in docs/decisions/)`,
        );
      }
    }
  }
  result.summary = `${count} headings`;
  return result;
}

const LINK = /\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;
const REFERENCE_DEFINITION = /^\s{0,3}\[[^\]]+\]:\s*(\S+)/;

/** Every relative link and `#anchor` in Markdown resolves. */
export function checkLinks(repo) {
  const result = { name: "links", errors: [], notices: [], summary: "" };
  const files = new Set(repo.paths);
  const dirs = new Set();
  for (const path of repo.paths) {
    for (
      let slash = path.indexOf("/");
      slash !== -1;
      slash = path.indexOf("/", slash + 1)
    ) {
      dirs.add(path.slice(0, slash));
    }
  }
  const anchorCache = new Map();
  let links = 0;
  let anchors = 0;
  const sources = markdownFiles(repo);
  for (const path of sources) {
    for (const line of proseLines(repo.read(path))) {
      const targets = [...line.text.matchAll(LINK)].map(
        (match) => match[1] ?? "",
      );
      const reference = REFERENCE_DEFINITION.exec(line.text)?.[1];
      if (reference !== undefined) targets.push(reference);
      for (const target of targets) {
        if (/^(?:[a-z][a-z+.-]*:|\/\/)/i.test(target)) continue;
        links++;
        const hash = target.indexOf("#");
        const where = `${path}:${line.number}`;
        let file;
        try {
          file = decodeURIComponent(
            hash === -1 ? target : target.slice(0, hash),
          );
        } catch {
          result.errors.push(
            `${where}: link ${target} is not valid percent-encoding`,
          );
          continue;
        }
        const anchor = hash === -1 ? "" : target.slice(hash + 1);
        const resolved =
          file === ""
            ? path
            : posix.normalize(posix.join(posix.dirname(path), file));
        if (
          resolved.startsWith("..") ||
          (!files.has(resolved) && !dirs.has(resolved.replace(/\/$/, "")))
        ) {
          result.errors.push(
            `${where}: link ${target} points at ${resolved}, which does not exist`,
          );
          continue;
        }
        if (anchor === "") continue;
        anchors++;
        if (!resolved.endsWith(".md")) {
          result.errors.push(
            `${where}: link ${target} has an anchor into a non-Markdown file; cite a symbol instead`,
          );
          continue;
        }
        let known = anchorCache.get(resolved);
        if (!known) {
          known = anchorsOf(repo.read(resolved));
          anchorCache.set(resolved, known);
        }
        if (!known.has(anchor)) {
          result.errors.push(
            `${where}: link ${target}: ${resolved} has no heading with anchor #${anchor}`,
          );
        }
      }
    }
  }
  if (links === 0)
    result.errors.push(
      "no relative Markdown links found; is --root the repository?",
    );
  result.summary = `${links} links (${anchors} with anchors) in ${sources.length} files`;
  return result;
}

/**
 * Every stage ID cited in code is explained somewhere under docs/. Whole files are
 * searched, not only comments: test names and log strings cite stage IDs too.
 */
export function checkStageIdsResolve(repo, allow) {
  const result = {
    name: "stage IDs resolve",
    errors: [],
    notices: [],
    summary: "",
  };
  const lookalikes = new Set(allow.notStageIds);
  const documented = new Set();
  for (const path of markdownFiles(repo).filter((path) =>
    path.startsWith("docs/"),
  )) {
    for (const { id } of stageIds(repo.read(path))) documented.add(id);
  }
  const firstSeen = new Map();
  const seenLookalikes = new Set();
  for (const path of codeFiles(repo)) {
    const text = repo.read(path);
    for (const { id, index } of stageIds(text)) {
      if (lookalikes.has(id)) {
        seenLookalikes.add(id);
        continue;
      }
      if (!firstSeen.has(id))
        firstSeen.set(id, `${path}:${lineAt(text, index)}`);
    }
  }
  for (const [id, where] of firstSeen) {
    if (!documented.has(id)) {
      result.errors.push(
        `${where}: stage ID ${id} is cited in code but explained nowhere under docs/; add it to its component doc or the glossary in docs/decisions/README.md, or drop the citation`,
      );
    }
  }
  for (const id of allow.notStageIds) {
    if (!seenLookalikes.has(id)) {
      result.notices.push(
        `scripts/check-repo.allow.json: notStageIds entry ${id} no longer occurs in code; remove it`,
      );
    }
  }
  if (firstSeen.size === 0)
    result.errors.push(
      "no stage IDs found in code comments; is --root the repository?",
    );
  result.summary = `${firstSeen.size} stage IDs cited in code`;
  return result;
}

/** AGENTS.md "Layout" names every `crates/*` dir and every top-level `docs/` entry. */
export function checkAgentsLayout(repo, allow) {
  const result = {
    name: "AGENTS.md layout",
    errors: [],
    notices: [],
    summary: "",
  };
  if (!repo.paths.includes(AGENTS_FILE)) {
    result.errors.push(`${AGENTS_FILE}: missing`);
    return result;
  }
  const text = repo.read(AGENTS_FILE);
  const block = /^## Layout\s*\n+```[^\n]*\n([\s\S]*?)\n```/m.exec(text)?.[1];
  if (block === undefined) {
    result.errors.push(
      `${AGENTS_FILE}: no "## Layout" heading followed by a fenced block`,
    );
    return result;
  }
  const listed = new Set(
    block
      .split("\n")
      .map((line) => line.trim().split(/\s+/)[0]?.replace(/\/$/, "") ?? "")
      .filter((entry) => entry !== ""),
  );
  const required = new Set();
  for (const path of repo.paths) {
    const parts = path.split("/");
    if (parts.length >= 3 && parts[0] === "crates")
      required.add(`crates/${parts[1]}`);
    if (parts.length >= 2 && parts[0] === "docs")
      required.add(`docs/${parts[1]}`);
  }
  const pending = new Set(
    allow.layoutPending.map((entry) => entry.replace(/\/$/, "")),
  );
  for (const entry of [...required].sort()) {
    if (listed.has(entry)) {
      if (pending.has(entry)) {
        result.notices.push(
          `scripts/check-repo.allow.json: layoutPending entry ${entry} is now in ${AGENTS_FILE}; remove it`,
        );
      }
    } else if (pending.has(entry)) {
      result.notices.push(
        `${AGENTS_FILE}: Layout does not name ${entry} yet (pending in scripts/check-repo.allow.json)`,
      );
    } else {
      result.errors.push(
        `${AGENTS_FILE}: the Layout block must name ${entry}; add a line for it`,
      );
    }
  }
  if (required.size === 0)
    result.errors.push(
      "no crates/ or docs/ entries found; is --root the repository?",
    );
  result.summary = `${required.size} crate and docs entries`;
  return result;
}

// ---------------------------------------------------------------------------
// E4: only dekto-gpui names GPUI, only dekto-js names rquickjs and only
// dekto-updates and dekto-net name an HTTP or TLS crate.

// The HTTP and TLS crates dekto-updates' HTTPS stack added to Cargo.lock (unit h1),
// which dekto-net shares (unit net-d),
// each with its family (`rustls-…`): ureq, ureq-proto, rustls, rustls-pki-types,
// rustls-webpki, webpki-roots, httparse and ring. Its other entries are left out:
// base64, untrusted, utf8-zero and windows-sys are general-purpose, and GPUI locks
// base64 and windows-sys too. flate2, which dekto-net inflates gzip with, is not one:
// it is general-purpose, and png, tiff and usvg lock it too.
const HTTP_FAMILIES = "(?:ureq|rustls|webpki|httparse)";

// Manifests match the bare crate name, so a rename (`package = "gpui"`) or a feature
// forward (`gpui/test-support`) is caught too; `dekto-gpui` is not a match. `crates` lists
// the crates a family may appear in.
const BOUNDARIES = [
  {
    crates: ["dekto-gpui"],
    what: "GPUI",
    name: "gpui(?:_[a-z0-9_]+)?",
    rule: "AGENTS.md invariant 4",
  },
  {
    crates: ["dekto-js"],
    what: "the JS engine",
    name: "rquickjs(?:_[a-z0-9_]+)?",
    rule: "AGENTS.md invariant 5",
  },
  {
    crates: ["dekto-updates", "dekto-net"],
    what: "an HTTP or TLS crate",
    name: `${HTTP_FAMILIES}(?:_[a-z0-9]+)*`,
    // Manifests take either spelling. ring, rustls' crypto provider, is matched in
    // manifests only: Rust code reaches it only through a dependency or a rustls
    // path, both caught, while a local `ring` module (a focus ring) is not a crate.
    manifestName: `${HTTP_FAMILIES}(?:[-_][a-z0-9]+)*|ring`,
    rule: "AGENTS.md Layout",
  },
].map((boundary) => ({
  ...boundary,
  inManifest: new RegExp(
    `(?<![\\w-])(?:${boundary.manifestName ?? boundary.name})(?![\\w-])`,
    "g",
  ),
  inSource: new RegExp(
    `(?<!\\w)(?:${boundary.name})::|\\b(?:use|extern\\s+crate)\\s+(?:${boundary.name})\\b`,
    "g",
  ),
}));

export function checkCrateBoundaries(repo) {
  const result = {
    name: "crate boundaries",
    errors: [],
    notices: [],
    summary: "",
  };
  let manifests = 0;
  let sources = 0;
  for (const path of repo.paths) {
    const crate = /^crates\/([^/]+)\//.exec(path)?.[1];
    if (crate === undefined || isSkipped(path)) continue;
    const isManifest = path === `crates/${crate}/Cargo.toml`;
    if (!isManifest && !path.endsWith(".rs")) continue;
    if (isManifest) manifests++;
    else sources++;
    const text = repo.read(path);
    const searched = isManifest ? stripTomlComments(text) : text;
    for (const boundary of BOUNDARIES) {
      if (boundary.crates.includes(crate)) continue;
      for (const match of searched.matchAll(
        isManifest ? boundary.inManifest : boundary.inSource,
      )) {
        result.errors.push(
          `${path}:${lineAt(searched, match.index)}: ${match[0].trim()} names ${boundary.what} outside crates/${boundary.crates.join(" and crates/")} (${boundary.rule}); route it through crates/${boundary.crates.join(" or crates/")}`,
        );
      }
    }
  }
  if (manifests === 0)
    result.errors.push(
      "no crates/*/Cargo.toml found; is --root the repository?",
    );
  result.summary = `${manifests} manifests, ${sources} Rust files`;
  return result;
}

// dekto-gpui's list math is engine-free, so it stays testable without a window and
// could move to its own crate. That crate was priced and declined (R-GPUI-10): its
// cfg(test) counters would need a feature and cross-crate inlining would change the
// list hot paths. These modules, with their directories, name no GPUI item instead;
// so does the window router (mw-5), which splits commits by window.
export const GPUI_FREE_MODULES = [
  "retained/list_anchor",
  "retained/list_binding",
  "retained/list_index",
  "retained/list_logical",
  "retained/list_sticky",
  "status_item/model",
  "window_router",
].map((name) => `crates/dekto-gpui/src/${name}`);

// E4's own matcher, so both checks agree on what naming GPUI means.
const GPUI_IN_SOURCE = BOUNDARIES[0].inSource;

/** The GPUI-free list modules and their test files name no GPUI item outside comments and strings. */
export function checkGpuiFreeModules(repo) {
  const result = {
    name: "GPUI-free list modules",
    errors: [],
    notices: [],
    summary: "",
  };
  let files = 0;
  for (const module of GPUI_FREE_MODULES) {
    if (!repo.paths.includes(`${module}.rs`)) {
      result.errors.push(
        `${module}.rs: missing; update GPUI_FREE_MODULES in scripts/check-repo.mjs if the module moved`,
      );
      continue;
    }
    for (const path of repo.paths) {
      if (path !== `${module}.rs` && !path.startsWith(`${module}/`)) continue;
      if (!path.endsWith(".rs")) continue;
      files++;
      const code = rustCode(repo.read(path));
      for (const match of code.matchAll(GPUI_IN_SOURCE)) {
        result.errors.push(
          `${path}:${lineAt(code, match.index)}: ${match[0].trim()} names GPUI in list math that must stay engine-free (GPUI_FREE_MODULES in scripts/check-repo.mjs); pass the values in from the list module`,
        );
      }
    }
  }
  result.summary = `${GPUI_FREE_MODULES.length} modules, ${files} Rust files`;
  return result;
}

// AGENTS.md Layout: dekto-module has no engine, GPUI or dekto-core dependency, so an
// app's own runner crate builds its native modules against it alone. Its manifest is read
// whole, as E4 reads manifests: a dev- or build-dependency counts too, since it would still
// build that crate for dekto-module's tests and let them lean on its types, and nothing in
// dekto-module needs one. A path, a `package =` rename and a feature forward are caught;
// gpui and rquickjs are E4's as well, and are named here so this rule stands alone.
const MODULE_MANIFEST = "crates/dekto-module/Cargo.toml";

const MODULE_FORBIDDEN =
  /(?<![\w-])(?:dekto[-_](?:core|gpui|js)|gpui(?:_[a-z0-9_]+)?|rquickjs(?:_[a-z0-9_]+)?)(?![\w-])/g;

/** crates/dekto-module/Cargo.toml names no engine, GPUI or dekto-core crate outside comments. */
export function checkModuleDependencies(repo) {
  return checkForbiddenDependencies(repo, {
    name: "dekto-module dependencies",
    manifest: MODULE_MANIFEST,
    constant: "MODULE_MANIFEST",
    forbidden: MODULE_FORBIDDEN,
    rule: "no engine, GPUI or dekto-core dependency",
    reason:
      "an app's runner crate builds its modules against dekto-module alone",
  });
}

// AGENTS.md Layout: dekto-storage, an app's key-value store, has no UI, JS or HTTP
// dependency, and dekto-core counts as UI (kv stream decision 7). The runner owns the store
// for the whole process and dekto-js reaches it through this crate, so neither builds
// anything for it beyond what it already has. The manifest is read whole, as above. The
// HTTP and TLS crates are E4's names, plus dekto-updates, the crate that carries them.
const STORAGE_MANIFEST = "crates/dekto-storage/Cargo.toml";

const STORAGE_FORBIDDEN = new RegExp(
  `(?<![\\w-])(?:dekto[-_](?:core|gpui|js|updates)|gpui(?:_[a-z0-9_]+)?|rquickjs(?:_[a-z0-9_]+)?|${HTTP_FAMILIES}(?:[-_][a-z0-9]+)*|ring)(?![\\w-])`,
  "g",
);

/** crates/dekto-storage/Cargo.toml names no engine, GPUI, dekto-core or HTTP crate outside comments. */
export function checkStorageDependencies(repo) {
  return checkForbiddenDependencies(repo, {
    name: "dekto-storage dependencies",
    manifest: STORAGE_MANIFEST,
    constant: "STORAGE_MANIFEST",
    forbidden: STORAGE_FORBIDDEN,
    rule: "no UI, JS or HTTP dependency",
    reason:
      "the runner and dekto-js share it without building dekto-core, GPUI, the engine or an HTTP stack for it",
  });
}

// AGENTS.md Layout: dekto-fs, the hardened file access dekto-assets, dekto-updates,
// dekto-storage and the runner share, depends on std, rustix and thiserror only. It
// sits below every crate that uses it, so it names no dekto crate (one would be a cycle or
// pull UI, JS or HTTP into dekto-assets and dekto-storage), no GPUI or engine crate and no
// HTTP or TLS crate. The manifest is read whole, as above; its own name is not a match.
const FS_MANIFEST = "crates/dekto-fs/Cargo.toml";

const FS_FORBIDDEN = new RegExp(
  `(?<![\\w-])(?:dekto[-_](?!fs(?![\\w-]))[a-z0-9_-]+|gpui(?:_[a-z0-9_]+)?|rquickjs(?:_[a-z0-9_]+)?|${HTTP_FAMILIES}(?:[-_][a-z0-9]+)*|ring)(?![\\w-])`,
  "g",
);

/** crates/dekto-fs/Cargo.toml names no dekto, GPUI, engine or HTTP crate outside comments. */
export function checkFsDependencies(repo) {
  return checkForbiddenDependencies(repo, {
    name: "dekto-fs dependencies",
    manifest: FS_MANIFEST,
    constant: "FS_MANIFEST",
    forbidden: FS_FORBIDDEN,
    rule: "std, rustix and thiserror only; no dekto, UI, JS or HTTP crate",
    reason:
      "assets, updates, storage and the runner build it without building anything of each other's",
  });
}

function checkForbiddenDependencies(
  repo,
  { name, manifest, constant, forbidden, rule, reason },
) {
  const result = { name, errors: [], notices: [], summary: "" };
  const crate = manifest.split("/")[1];
  if (!repo.paths.includes(manifest)) {
    result.errors.push(
      `${manifest}: missing; update ${constant} in scripts/check-repo.mjs if the crate moved`,
    );
    return result;
  }
  const text = stripTomlComments(repo.read(manifest));
  for (const match of text.matchAll(forbidden)) {
    result.errors.push(
      `${manifest}:${lineAt(text, match.index)}: ${match[0]} is a dependency ${crate} must not have (AGENTS.md Layout: ${rule}); ${reason}`,
    );
  }
  result.summary = "1 manifest";
  return result;
}

// AGENTS.md Layout: dekto-thread, the bounded worker stop that dekto-net and the runner
// share, depends on std only, so a crate as low as dekto-net builds nothing else for it.
// Any dependency table counts, by name or by dotted key, for any target and in either
// spelling (`dev-dependencies` or Cargo's older `dev_dependencies`).
const THREAD_MANIFEST = "crates/dekto-thread/Cargo.toml";

const THREAD_DEPENDENCY_TABLE =
  /^[ \t]*(?:\[[ \t]*)?(?:target\.(?:'[^'\n]*'|"[^"\n]*"|[^.\s\]]+)\.)?(?:(?:dev|build)[-_])?dependencies(?=[ \t]*[.=\]])/gm;

/** crates/dekto-thread/Cargo.toml has no dependency table outside comments. */
export function checkThreadDependencies(repo) {
  const result = {
    name: "dekto-thread dependencies",
    errors: [],
    notices: [],
    summary: "",
  };
  if (!repo.paths.includes(THREAD_MANIFEST)) {
    result.errors.push(
      `${THREAD_MANIFEST}: missing; update THREAD_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    );
    return result;
  }
  const manifest = stripTomlComments(repo.read(THREAD_MANIFEST));
  for (const match of manifest.matchAll(THREAD_DEPENDENCY_TABLE)) {
    const table = match[0].trim().replace(/^\[[ \t]*/, "");
    result.errors.push(
      `${THREAD_MANIFEST}:${lineAt(manifest, match.index)}: ${table} is a dependency table dekto-thread must not have (AGENTS.md Layout: std only); dekto-net and the runner build it without building anything else`,
    );
  }
  result.summary = "1 manifest";
  return result;
}

// AGENTS.md Layout: dekto-net, the HTTP client behind `fetch`, has no UI or JS
// dependency, so the client is tested and built without a window or an engine and the
// runner alone joins it to dekto-js. Its manifest is read whole, as the dekto-module rule
// reads its own, so a dev- or build-dependency, a rename or a feature forward counts too.
const NET_MANIFEST = "crates/dekto-net/Cargo.toml";

const NET_FORBIDDEN =
  /(?<![\w-])(?:dekto[-_](?:gpui|js)|gpui(?:_[a-z0-9_]+)?|rquickjs(?:_[a-z0-9_]+)?)(?![\w-])/g;

// dekto-updates builds on dekto-net's transport, so dekto-net naming it, even for tests,
// is a cycle: its tests would link a second copy of dekto-net (unit net-testing).
const NET_CYCLE = /(?<![\w-])dekto[-_]updates(?![\w-])/g;

/** crates/dekto-net/Cargo.toml names no UI or JS crate outside comments. */
export function checkNetDependencies(repo) {
  const result = {
    name: "dekto-net dependencies",
    errors: [],
    notices: [],
    summary: "",
  };
  if (!repo.paths.includes(NET_MANIFEST)) {
    result.errors.push(
      `${NET_MANIFEST}: missing; update NET_MANIFEST in scripts/check-repo.mjs if the crate moved`,
    );
    return result;
  }
  const manifest = stripTomlComments(repo.read(NET_MANIFEST));
  for (const match of manifest.matchAll(NET_FORBIDDEN)) {
    result.errors.push(
      `${NET_MANIFEST}:${lineAt(manifest, match.index)}: ${match[0]} is a dependency dekto-net must not have (AGENTS.md Layout: no UI or JS dependency); the runner joins the client to dekto-js`,
    );
  }
  for (const match of manifest.matchAll(NET_CYCLE)) {
    result.errors.push(
      `${NET_MANIFEST}:${lineAt(manifest, match.index)}: ${match[0]} depends on dekto-net, so dekto-net must not depend on it, not even for tests; put shared test support in dekto_net::testing`,
    );
  }
  result.summary = "1 manifest";
  return result;
}

// ---------------------------------------------------------------------------
// E5: file-size ratchet.

export function checkFileSizes(repo, allow) {
  const result = { name: "file sizes", errors: [], notices: [], summary: "" };
  const listed = new Map(Object.entries(allow.fileSize));
  const seen = new Set();
  let checked = 0;
  for (const path of repo.paths) {
    if (!SIZE_CHECKED.test(path) || isSkipped(path)) continue;
    checked++;
    const lines = lineCount(repo.read(path));
    const limit = listed.get(path);
    if (limit === undefined) {
      if (lines > FILE_SIZE_LIMIT) {
        result.errors.push(
          `${path}: ${lines} lines, over the ${FILE_SIZE_LIMIT}-line limit; split it (the allowlist in scripts/check-repo.allow.json is only for files that were already over)`,
        );
      }
      continue;
    }
    seen.add(path);
    if (lines > limit) {
      result.errors.push(
        `${path}: grew from ${limit} to ${lines} lines; listed files may only shrink, so move code out until it is at most ${limit}`,
      );
    } else if (lines <= FILE_SIZE_LIMIT) {
      result.notices.push(
        `${path}: ${lines} lines, under the limit now; remove it from scripts/check-repo.allow.json`,
      );
    } else if (lines < limit) {
      result.notices.push(
        `${path}: shrank to ${lines} lines; lower its entry in scripts/check-repo.allow.json from ${limit}`,
      );
    }
  }
  for (const path of listed.keys()) {
    if (!seen.has(path))
      result.notices.push(
        `${path}: listed in scripts/check-repo.allow.json but gone; remove it`,
      );
  }
  if (checked === 0)
    result.errors.push(
      "no .rs/.ts/.tsx files found; is --root the repository?",
    );
  result.summary = `${checked} files, ${listed.size} allowlisted`;
  return result;
}

// ---------------------------------------------------------------------------
// Test-hook ratchet: dekto-gpui production files reach their tests through one-line
// hooks (docs/gpui/README.md "Test hooks in production files"); both counts may only
// fall. `#[cfg(test)]` is the exact attribute, so `any(test, ..)` gates, shared with
// the benchmarks, are not counted.

const GPUI_SOURCE = /^crates\/dekto-gpui\/src\/.*\.rs$/;
const CFG_TEST = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
const TEST_COUNT_CALL = /(?<![\w$])test_count\s*!/g;
const MACRO_RULES = /\bmacro_rules\s*!\s*\w+\s*[({[]/g;
const CLOSING = { "(": ")", "[": "]", "{": "}" };

/** `code` with every `macro_rules!` body blanked, so a macro calling itself is no call site. */
function withoutMacroBodies(code) {
  let out = code;
  for (const match of code.matchAll(MACRO_RULES)) {
    const open = match.index + match[0].length - 1;
    const opener = code[open] ?? "";
    let depth = 0;
    let close = open;
    for (; close < code.length; close++) {
      if (code[close] === opener) depth++;
      else if (code[close] === CLOSING[opener] && --depth === 0) break;
    }
    out =
      out.slice(0, open) +
      out.slice(open, close + 1).replace(/[^\n]/g, " ") +
      out.slice(close + 1);
  }
  return out;
}

const HOOKS = [
  {
    key: "cfgTest",
    what: "#[cfg(test)] attributes",
    count: (code) => [...code.matchAll(CFG_TEST)].length,
  },
  {
    key: "testCount",
    what: "test_count! call sites",
    count: (code) =>
      [...withoutMacroBodies(code).matchAll(TEST_COUNT_CALL)].length,
  },
];

export function checkTestHooks(repo, allow) {
  const result = {
    name: "dekto-gpui test hooks",
    errors: [],
    notices: [],
    summary: "",
  };
  const ceilings = allow.gpuiTestHooks;
  const files = repo.paths.filter(
    (path) =>
      GPUI_SOURCE.test(path) && !TEST_FILE.test(path) && !isSkipped(path),
  );
  if (files.length === 0) {
    result.errors.push(
      "no dekto-gpui production files found; is --root the repository?",
    );
    return result;
  }
  const perFile = files.map((path) => {
    const code = rustCode(repo.read(path));
    return { path, counts: HOOKS.map((hook) => hook.count(code)) };
  });
  const totals = [];
  HOOKS.forEach((hook, index) => {
    const total = perFile.reduce(
      (sum, file) => sum + (file.counts[index] ?? 0),
      0,
    );
    totals.push(`${total} ${hook.what}`);
    const ceiling = ceilings?.[hook.key];
    if (typeof ceiling !== "number") {
      result.errors.push(
        `scripts/check-repo.allow.json: gpuiTestHooks.${hook.key} must be the ceiling for ${hook.what} in dekto-gpui production files (${total} today)`,
      );
    } else if (total > ceiling) {
      const largest = perFile
        .filter((file) => (file.counts[index] ?? 0) > 0)
        .sort(
          (left, right) =>
            (right.counts[index] ?? 0) - (left.counts[index] ?? 0) ||
            left.path.localeCompare(right.path),
        )
        .slice(0, 5)
        .map((file) => `${file.path} ${file.counts[index]}`)
        .join(", ");
      result.errors.push(
        `crates/dekto-gpui/src: ${total} ${hook.what} in production files, over the ceiling of ${ceiling} in scripts/check-repo.allow.json; move the test code into a test file (docs/gpui/README.md "Test hooks in production files"). Most: ${largest}`,
      );
    } else if (total < ceiling) {
      result.notices.push(
        `crates/dekto-gpui/src: ${total} ${hook.what} in production files; lower gpuiTestHooks.${hook.key} in scripts/check-repo.allow.json from ${ceiling}`,
      );
    }
  });
  result.summary = `${totals.join(", ")} in ${files.length} production files`;
  return result;
}

// ---------------------------------------------------------------------------
// dekto-gpui keys its node tables with dekto-core's NodeMap and NodeSet, whose hash
// costs the same whether or not LLVM inlines it; std's SipHash once made a 5,000-row
// mount 25% slower when its inlining flipped (crates/dekto-core/src/node_hash.rs). Only
// a spelled-out key is seen: a table whose key type is inferred is not. accesskit's
// NodeId is another type, so only a bare or `dekto_core::` path counts. dekto-core and
// dekto-js hold no std table keyed by node identity today, so they are not scanned.

const NODE_KEYED_STD_TABLE =
  /(?<![\w$])Hash(?:Map|Set)\s*(?:::\s*)?<\s*(?:(?:::\s*)?dekto_core\s*::\s*)?NodeId(?![\w$])/g;

export function checkNodeTables(repo) {
  const result = {
    name: "dekto-gpui node tables",
    errors: [],
    notices: [],
    summary: "",
  };
  const files = repo.paths.filter(
    (path) =>
      GPUI_SOURCE.test(path) && !TEST_FILE.test(path) && !isSkipped(path),
  );
  if (files.length === 0) {
    result.errors.push(
      "no dekto-gpui production files found; is --root the repository?",
    );
    return result;
  }
  for (const path of files) {
    const code = rustCode(repo.read(path));
    for (const match of code.matchAll(NODE_KEYED_STD_TABLE)) {
      result.errors.push(
        `${path}:${lineAt(code, match.index)}: ${match[0].replace(/\s+/g, "")} keys a std table by node identity; use dekto_core::NodeMap or NodeSet (crates/dekto-core/src/node_hash.rs)`,
      );
    }
  }
  result.summary = `${files.length} production files`;
  return result;
}

// ---------------------------------------------------------------------------
// Integration test crate roots are test code (AGENTS.md "Test code may panic").

const TEST_CRATE_ROOT = /^crates\/[^/]+\/tests\/(?:[^/]+\.rs|[^/]+\/main\.rs)$/;

/**
 * The inner attributes a Rust crate root opens with, whitespace removed, read past
 * comments and blank lines.
 */
function leadingInnerAttributes(text) {
  const code = rustCode(text);
  const found = [];
  let index = 0;
  for (;;) {
    while (/\s/.test(code[index] ?? "")) index++;
    const open = /^#\s*!\s*\[/.exec(code.slice(index, index + 64));
    if (!open) return found;
    let depth = 0;
    let close = index + open[0].length - 1;
    for (; close < code.length; close++) {
      if (code[close] === "[") depth++;
      else if (code[close] === "]" && --depth === 0) break;
    }
    found.push(code.slice(index, close + 1).replace(/\s+/g, ""));
    index = close + 1;
  }
}

// Clippy reads the crate as test code from the attribute wherever it sits among the
// crate's inner attributes, so a feature gate may come first.
export function checkTestCrateRoots(repo) {
  const result = {
    name: "test crate roots",
    errors: [],
    notices: [],
    summary: "",
  };
  const roots = repo.paths.filter(
    (path) => TEST_CRATE_ROOT.test(path) && !isSkipped(path),
  );
  for (const path of roots) {
    if (!leadingInnerAttributes(repo.read(path)).includes("#![cfg(test)]")) {
      result.errors.push(
        `${path}: an integration test crate root must open with #![cfg(test)] (after comments and other inner attributes), so clippy reads it as test code`,
      );
    }
  }
  if (roots.length === 0)
    result.errors.push(
      "no crates/*/tests/*.rs crate roots found; is --root the repository?",
    );
  result.summary = `${roots.length} crate roots`;
  return result;
}

// ---------------------------------------------------------------------------
// E6: a protocol bump rewrites only the fixtures that test versions. The loaders give
// every other batch the current version (fixtures/protocol/README.md "Versions").

/**
 * How many `version` members each fixture that tests versions states. A count, not a
 * free pass: an ordinary batch in these files carries no version either.
 */
export const FIXTURE_VERSIONS = {
  // Each holds one batch at an old version that apply refuses with the `version` error.
  "fixtures/protocol/stepper.json": 1,
  "fixtures/protocol/style-boundaries.json": 1,
  "fixtures/protocol/table.json": 1,
  // Startup messages at an old version, which decoding refuses.
  "fixtures/protocol/host-api.json": 3,
  // Not the protocol's: each of the three native modules states its module version.
  "fixtures/module-types/example.json": 3,
};

const FIXTURE = /^fixtures\/.+\.json$/;

/** The path (`steps[0].batch`) of every object inside `value` that has a `version` member. */
function versionedObjects(value, path = "") {
  if (Array.isArray(value)) {
    return value.flatMap((entry, index) =>
      versionedObjects(entry, `${path}[${index}]`),
    );
  }
  if (typeof value !== "object" || value === null) return [];
  const found = Object.hasOwn(value, "version") ? [path || "the root"] : [];
  for (const [key, entry] of Object.entries(value)) {
    found.push(
      ...versionedObjects(entry, path === "" ? key : `${path}.${key}`),
    );
  }
  return found;
}

/**
 * A fixture states no `version`, except the counted ones in FIXTURE_VERSIONS, and no
 * `expected` in a step's `version` error, which the loaders fill in too.
 */
export function checkFixtureVersions(repo) {
  const result = {
    name: "fixture versions",
    errors: [],
    notices: [],
    summary: "",
  };
  const allowed = new Map(Object.entries(FIXTURE_VERSIONS));
  const files = repo.paths.filter((path) => FIXTURE.test(path));
  for (const path of files) {
    let fixture;
    try {
      fixture = JSON.parse(repo.read(path));
    } catch (error) {
      result.errors.push(`${path}: not JSON: ${error.message}`);
      continue;
    }
    const steps = Array.isArray(fixture?.steps) ? fixture.steps : [];
    for (const [index, step] of steps.entries()) {
      const reason = step?.error?.reason;
      if (reason?.code === "version" && Object.hasOwn(reason, "expected"))
        result.errors.push(
          `${path}: steps[${index}].error.reason states \`expected\`; remove it, the fixture loaders add the current version`,
        );
    }
    const found = versionedObjects(fixture);
    const expected = allowed.get(path) ?? 0;
    if (found.length > expected) {
      const shown = found.length > 4 ? [...found.slice(0, 3), "…"] : found;
      result.errors.push(
        `${path}: version members: ${found.length} (${shown.join(", ")}), but FIXTURE_VERSIONS in scripts/check-repo.mjs allows ${expected}; remove the version, the fixture loaders add the current one`,
      );
    } else if (found.length < expected) {
      result.errors.push(
        `${path}: version members: ${found.length}, but FIXTURE_VERSIONS in scripts/check-repo.mjs lists ${expected}; lower or remove its entry`,
      );
    }
  }
  for (const path of allowed.keys()) {
    if (!files.includes(path)) {
      result.errors.push(
        `${path}: missing; update FIXTURE_VERSIONS in scripts/check-repo.mjs if the fixture moved`,
      );
    }
  }
  result.summary = `${files.length} fixtures, ${allowed.size} test versions`;
  return result;
}

// ---------------------------------------------------------------------------
// E7′: the same helper copied into several test files. An empty body is no helper
// (trait methods a test implements as no-ops), and neither is a Rust body that is one
// literal (a trait's `fn name(&self) -> &str { "a" }`), since Rust bodies are compared
// with their literals masked. A trait-impl method groups with the same
// trait's methods, whatever type implements it: three `Drop` guards with one body are a
// copy. An inherent method with a one-line body groups only with methods of the same
// `impl` type: a one-line `take_events` on two different harnesses is not a copy, but a
// longer body on several harnesses is.

/** The index of the `}` that closes the `{` at `open` in masked Rust `code`. */
function closingBrace(code, open) {
  let braces = 0;
  let close = open;
  for (; close < code.length; close++) {
    if (code[close] === "{") braces++;
    else if (code[close] === "}" && --braces === 0) break;
  }
  return close;
}

/**
 * The self type and the trait (`""` for an inherent impl) an `impl` header names,
 * without the impl's generics or `where`.
 */
function implTarget(header) {
  let text = header.trim();
  if (text.startsWith("<")) {
    let angles = 0;
    let index = 0;
    for (; index < text.length; index++) {
      if (text[index] === "<") angles++;
      else if (text[index] === ">" && text[index - 1] !== "-" && --angles === 0)
        break;
    }
    text = text.slice(index + 1);
  }
  const [target = ""] = text.split(/\swhere\s/);
  const parts = target.split(/\sfor\s/);
  const type = (parts.at(-1) ?? "").replace(/\s+/g, "");
  const trait = parts.length > 1 ? (parts[0] ?? "").replace(/\s+/g, "") : "";
  return { type, trait };
}

/** Every `impl` block in masked Rust `code`: its body's span, self type and trait. */
function rustImplBlocks(code) {
  const blocks = [];
  // An item-position `impl`; `-> impl Trait` and `x: impl Trait` follow other tokens.
  for (const match of code.matchAll(
    /(?:^|[;{}\]])\s*(?:unsafe\s+)?impl(?!\w)/g,
  )) {
    const start = match.index + match[0].length;
    let depth = 0;
    let open = -1;
    for (let index = start; index < code.length; index++) {
      const char = code[index];
      if (char === "(" || char === "[") depth++;
      else if (char === ")" || char === "]") depth--;
      else if (depth === 0 && char === ";") break;
      else if (depth === 0 && char === "{") {
        open = index;
        break;
      }
    }
    if (open === -1) continue;
    blocks.push({
      open,
      close: closingBrace(code, open),
      ...implTarget(code.slice(start, open)),
    });
  }
  return blocks;
}

// A Rust numeric literal: digits with an optional fraction, exponent and suffix. A
// literal after a lone `.` is a tuple field (`pair.0`), not a number; one after `..`
// is a range bound.
const RUST_NUMBER = /(?:(?<![\w.])|(?<=\.\.=?))\d\w*(?:\.\d\w*)?/g;

// The mark that stands for any literal in a compared body. Copies that differ only in a
// message, a path prefix or a constant are still copies: the shared helper takes the
// difference as a parameter.
const LITERAL_MARK = "\u0001";

/**
 * Every fn in Rust `text` with a body for grouping copies: comments dropped, whitespace
 * normalised, and each string, char and numeric literal replaced by one mark.
 */
function rustFunctions(text) {
  const spans = lexRust(text);
  const masked = [];
  const clean = [];
  const normal = [];
  for (const span of spans) {
    const slice = text.slice(span.start, span.end);
    const blank = slice.replace(/[^\n]/g, " ");
    masked.push(span.kind === "code" ? slice : blank);
    clean.push(span.kind === "comment" ? blank : slice);
    if (span.kind === "comment") normal.push(blank);
    else if (span.kind === "literal")
      normal.push(`${LITERAL_MARK}${blank.slice(1)}`);
    else
      normal.push(
        slice.replace(
          RUST_NUMBER,
          (number) => `${LITERAL_MARK}${" ".repeat(number.length - 1)}`,
        ),
      );
  }
  const code = masked.join("");
  const cleaned = clean.join("");
  const normalised = normal.join("");
  const blocks = rustImplBlocks(code);
  const found = [];
  for (const match of code.matchAll(/(?<!\w)fn\s+([A-Za-z_]\w*)/g)) {
    let depth = 0;
    let open = -1;
    for (
      let index = match.index + match[0].length;
      index < code.length;
      index++
    ) {
      const char = code[index];
      if (char === "(" || char === "[") depth++;
      else if (char === ")" || char === "]") depth--;
      else if (depth === 0 && char === ";") break;
      else if (depth === 0 && char === "{") {
        open = index;
        break;
      }
    }
    if (open === -1) continue;
    const close = closingBrace(code, open);
    const body = normalised
      .slice(open, close + 1)
      .replace(/\s+/g, " ")
      .replace(/ ?([^\w\s]) ?/g, "$1");
    // The innermost `impl` holding the fn; blocks are in source order, so the last
    // one that contains it is the innermost.
    const block = blocks.findLast(
      (block) => block.open < match.index && match.index < block.close,
    );
    const lines = cleaned
      .slice(open + 1, close)
      .split("\n")
      .filter((line) => line.trim() !== "").length;
    let owner = "";
    if (block?.trait) owner = `trait ${block.trait}`;
    else if (block && lines <= 1) owner = `type ${block.type}`;
    found.push({ name: match[1] ?? "", owner, body });
  }
  return found;
}

const TYPE_POSITION = new Set([
  ts.SyntaxKind.ColonToken,
  ts.SyntaxKind.BarToken,
  ts.SyntaxKind.AmpersandToken,
  ts.SyntaxKind.LessThanToken,
  ts.SyntaxKind.CommaToken,
  ts.SyntaxKind.OpenParenToken,
  ts.SyntaxKind.EqualsGreaterThanToken,
  ts.SyntaxKind.EqualsToken,
  ts.SyntaxKind.ExtendsKeyword,
  ts.SyntaxKind.QuestionToken,
]);

function typeScriptFunctions(text, path) {
  const { tokens } = lexTypeScript(text, path);
  const found = [];
  for (let index = 0; index < tokens.length; index++) {
    if (tokens[index]?.kind !== ts.SyntaxKind.FunctionKeyword) continue;
    let cursor = index + 1;
    if (tokens[cursor]?.kind === ts.SyntaxKind.AsteriskToken) cursor++;
    const name = tokens[cursor];
    if (name?.kind !== ts.SyntaxKind.Identifier) continue;
    let depth = 0;
    let open = -1;
    for (cursor++; cursor < tokens.length; cursor++) {
      const kind = tokens[cursor]?.kind;
      if (
        kind === ts.SyntaxKind.OpenBraceToken &&
        depth === 0 &&
        !TYPE_POSITION.has(tokens[cursor - 1]?.kind ?? 0)
      ) {
        open = cursor;
        break;
      }
      if (
        kind === ts.SyntaxKind.OpenParenToken ||
        kind === ts.SyntaxKind.OpenBracketToken ||
        kind === ts.SyntaxKind.OpenBraceToken ||
        kind === ts.SyntaxKind.LessThanToken
      ) {
        depth++;
      } else if (
        kind === ts.SyntaxKind.CloseParenToken ||
        kind === ts.SyntaxKind.CloseBracketToken ||
        kind === ts.SyntaxKind.CloseBraceToken ||
        kind === ts.SyntaxKind.GreaterThanToken
      ) {
        depth--;
      } else if (depth === 0 && kind === ts.SyntaxKind.SemicolonToken) {
        break;
      }
    }
    if (open === -1) continue;
    let braces = 0;
    let close = open;
    for (; close < tokens.length; close++) {
      const kind = tokens[close]?.kind;
      if (kind === ts.SyntaxKind.OpenBraceToken) braces++;
      else if (kind === ts.SyntaxKind.CloseBraceToken && --braces === 0) break;
    }
    const body = tokens
      .slice(open, close + 1)
      .map((token) => token.text)
      .join(" ");
    found.push({ name: name.text, body });
  }
  return found;
}

export function checkDuplicateHelpers(repo, allow) {
  const result = {
    name: "duplicate test helpers",
    errors: [],
    notices: [],
    summary: "",
  };
  const allowed = new Set(allow.duplicates);
  const groups = new Map();
  const files = repo.paths.filter(
    (path) =>
      TEST_FILE.test(path) && SIZE_CHECKED.test(path) && !isSkipped(path),
  );
  for (const path of files) {
    const text = repo.read(path);
    const functions = path.endsWith(".rs")
      ? rustFunctions(text)
      : typeScriptFunctions(text, path);
    for (const { name, owner = "", body } of functions) {
      if (/^\{\s*\}$/.test(body) || body === `{${LITERAL_MARK}}`) continue;
      const key = `${name}\u0000${owner}\u0000${body}`;
      let group = groups.get(key);
      if (!group) {
        group = { name, files: new Set() };
        groups.set(key, group);
      }
      group.files.add(path);
    }
  }
  const copied = [...groups.values()]
    .filter((group) => group.files.size >= DUPLICATE_FILE_COUNT)
    .sort(
      (left, right) =>
        right.files.size - left.files.size ||
        left.name.localeCompare(right.name),
    );
  const reported = copied.filter((group) => !allowed.has(group.name));
  for (const group of reported) {
    const files = [...group.files].sort();
    const shown = files.length > 4 ? [...files.slice(0, 3), "…"] : files;
    const message = `${files[0]}: fn ${group.name} has the same body in ${files.length} test files (${shown.join(", ")}); move it into a shared test-support module`;
    if (DUPLICATES_FAIL) result.errors.push(message);
    else result.notices.push(message);
  }
  for (const name of allowed) {
    if (!copied.some((group) => group.name === name)) {
      result.notices.push(
        `scripts/check-repo.allow.json: duplicates entry ${name} is no longer copied; remove it`,
      );
    }
  }
  if (files.length === 0)
    result.errors.push("no test files found; is --root the repository?");
  const top = reported
    .slice(0, 8)
    .map((group) => `${group.name}×${group.files.size}`)
    .join(", ");
  result.summary = `${reported.length} copied groups in ${files.length} test files${DUPLICATES_FAIL ? "" : " (report-only)"}${top ? `: ${top}` : ""}`;
  return result;
}

// ---------------------------------------------------------------------------
// E11: stage tags in code comments (report-only).

function areaOf(path) {
  return (
    /^(?:crates|packages|examples)\/[^/]+/.exec(path)?.[0] ??
    (path.includes("/") ? (path.split("/")[0] ?? path) : ".")
  );
}

export function countStageTags(repo, allow) {
  const result = {
    name: "stage tags in comments",
    errors: [],
    notices: [],
    summary: "",
  };
  const lookalikes = new Set(allow.notStageIds);
  const counts = new Map();
  for (const path of codeFiles(repo)) {
    for (const comment of commentsIn(repo, path)) {
      for (const { id } of stageIds(comment.text)) {
        if (lookalikes.has(id)) continue;
        const area = areaOf(path);
        counts.set(area, (counts.get(area) ?? 0) + 1);
      }
    }
  }
  const total = [...counts.values()].reduce((sum, count) => sum + count, 0);
  const parts = [...counts.entries()]
    .sort((left, right) => right[1] - left[1])
    .map(([area, count]) => `${area} ${count}`)
    .join(", ");
  result.summary = `${total} (report-only)${parts ? `: ${parts}` : ""}`;
  return result;
}

// ---------------------------------------------------------------------------
// One release: the npm packages, the Rust workspace (the runner's `--version`) and every
// lock file that names a workspace crate carry the same version.

const RELEASE_PACKAGES = [
  "packages/dekto/package.json",
  "packages/dekto-cli/package.json",
  "packages/runner-darwin-arm64/package.json",
  "packages/create-dekto/package.json",
];
const RELEASE_LOCKS = ["Cargo.lock", "examples/native/native/Cargo.lock"];
const RENDERER_FILE = "packages/dekto/src/host-config.ts";

/** Each `version` the lock gives a `dekto-*` crate, which comes from no registry or git. */
function lockedCrateVersions(text) {
  const found = [];
  for (const block of text.split(/^\[\[package\]\]$/m)) {
    const name = /^name = "(dekto-[\w-]+)"$/m.exec(block)?.[1];
    if (name === undefined || /^source = /m.test(block)) continue;
    found.push({ name, version: /^version = "([^"]*)"$/m.exec(block)?.[1] });
  }
  return found;
}

export function checkReleaseVersions(repo) {
  const result = {
    name: "release versions",
    errors: [],
    notices: [],
    summary: "",
  };
  const present = new Set(repo.paths);
  const read = (path) => {
    if (present.has(path)) return repo.read(path);
    result.errors.push(`${path}: missing; it states the release's version`);
    return null;
  };
  const manifest = read("Cargo.toml");
  const workspace =
    manifest === null
      ? undefined
      : /^\[workspace\.package\]\n(?:[^[\n].*\n)*?version = "([^"]*)"$/m.exec(
          manifest,
        )?.[1];
  if (workspace === undefined) {
    if (manifest !== null)
      result.errors.push(
        'Cargo.toml: no version = "…" in [workspace.package]; the runner states that version',
      );
    return result;
  }
  const stated = (what, version) => {
    if (version !== workspace)
      result.errors.push(
        `${what}: version ${version ?? "missing"}, but Cargo.toml's [workspace.package] is ${workspace}; one release has one version`,
      );
  };
  for (const path of RELEASE_PACKAGES) {
    const text = read(path);
    if (text !== null) stated(path, JSON.parse(text).version);
  }
  for (const path of RELEASE_LOCKS) {
    const text = read(path);
    if (text === null) continue;
    const crates = lockedCrateVersions(text);
    if (crates.length === 0)
      result.errors.push(`${path}: names no dekto-* crate of this workspace`);
    for (const { name, version } of crates) stated(`${path} ${name}`, version);
  }
  const renderer = read(RENDERER_FILE);
  if (renderer !== null)
    stated(
      `${RENDERER_FILE} rendererVersion`,
      /rendererVersion: "([^"]*)"/.exec(renderer)?.[1],
    );
  result.summary = `${workspace} in ${RELEASE_PACKAGES.length} packages, ${RELEASE_LOCKS.length} locks and the renderer`;
  return result;
}

// ---------------------------------------------------------------------------

export const CHECKS = [
  checkProtocolVersion,
  checkLineCitations,
  checkHeadingStageIds,
  checkLinks,
  checkStageIdsResolve,
  checkAgentsLayout,
  checkCrateBoundaries,
  checkGpuiFreeModules,
  checkModuleDependencies,
  checkStorageDependencies,
  checkNetDependencies,
  checkFsDependencies,
  checkThreadDependencies,
  checkFileSizes,
  checkTestHooks,
  checkNodeTables,
  checkTestCrateRoots,
  checkFixtureVersions,
  checkDuplicateHelpers,
  checkReleaseVersions,
  countStageTags,
];

/** @returns {CheckResult[]} */
export function runChecks(repo, allow) {
  return CHECKS.map((check) => check(repo, allow));
}

function listFiles(root) {
  try {
    const output = execFileSync(
      "git",
      [
        "-C",
        root,
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
      ],
      {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
        maxBuffer: 64 * 1024 * 1024,
      },
    );
    // Tracked files deleted from the working tree are not part of the checkout.
    return [...new Set(output.split("\0"))]
      .filter((path) => path !== "" && existsSync(join(root, path)))
      .sort();
  } catch {
    const found = [];
    const walk = (dir) => {
      for (const entry of readdirSync(join(root, dir), {
        withFileTypes: true,
      })) {
        if (SKIPPED_DIRS.has(entry.name)) continue;
        const path = dir === "" ? entry.name : `${dir}/${entry.name}`;
        if (entry.isDirectory()) walk(path);
        else found.push(path);
      }
    };
    walk("");
    return found.sort();
  }
}

/** Reads a repository from disk; `read` caches, since several checks share files. */
export function loadRepo(root) {
  const cache = new Map();
  return {
    paths: listFiles(root),
    read(path) {
      let text = cache.get(path);
      if (text === undefined) {
        text = readFileSync(join(root, path), "utf8");
        cache.set(path, text);
      }
      return text;
    },
  };
}

function main(argv) {
  let root = fileURLToPath(new URL("..", import.meta.url));
  let verbose = false;
  for (let index = 0; index < argv.length; index++) {
    if (argv[index] === "--root") root = argv[++index] ?? root;
    else if (argv[index] === "--verbose") verbose = true;
    else {
      console.error(
        `check-repo: unknown argument ${argv[index]}; usage: check-repo.mjs [--root DIR] [--verbose]`,
      );
      return 2;
    }
  }
  const started = performance.now();
  const allow = JSON.parse(
    readFileSync(join(root, "scripts/check-repo.allow.json"), "utf8"),
  );
  const results = runChecks(loadRepo(root), allow);
  let failed = 0;
  for (const result of results) {
    for (const error of result.errors) console.error(`error: ${error}`);
    failed += result.errors.length;
    const shown = verbose ? result.notices : result.notices.slice(0, 3);
    for (const notice of shown) console.log(`note: ${notice}`);
    if (shown.length < result.notices.length) {
      console.log(
        `note: ${result.notices.length - shown.length} more ${result.name} notes (--verbose lists them)`,
      );
    }
    console.log(
      `check-repo ${result.name}: ${result.errors.length === 0 ? "ok" : `${result.errors.length} failed`}; ${result.summary}`,
    );
  }
  console.log(
    `check-repo: ${failed === 0 ? "passed" : `${failed} failures`} in ${Math.round(performance.now() - started)} ms`,
  );
  return failed === 0 ? 0 : 1;
}

// The loader resolves symlinks in import.meta.url but not in argv, so compare real
// paths; otherwise a run through a symlinked path (/tmp on macOS) checks nothing.
if (
  process.argv[1] &&
  realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  process.exitCode = main(process.argv.slice(2));
}
