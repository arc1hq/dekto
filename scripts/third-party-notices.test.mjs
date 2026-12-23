import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  buildNotices,
  chooseLicences,
  classifyText,
  firstDifference,
  NOTICES_FILE,
  parseExpression,
  splitCopyright,
} from "./third-party-notices.mjs";

// The notices script over packages made up here; `pnpm check`'s notices step runs it on the
// real Cargo.lock.

const MIT = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software, to deal in the Software without restriction.`;
const APACHE = `                              Apache License
                        Version 2.0, January 2004

   Copyright [yyyy] [name of copyright owner]`;

/** A package with these files at its top or below it. */
function pkg({ name, version = "1.0.0", license, files = {}, authors = [] }) {
  return {
    name,
    version,
    license,
    authors,
    source: "registry",
    workspace: false,
    list: () => Object.keys(files).sort(),
    read: (path) => files[path],
  };
}

function build(crates, rules = {}) {
  return buildNotices({
    crates,
    bundled: [],
    cli: [],
    standard: (id) => (id === "MIT" ? MIT : APACHE),
    settled: new Map(),
    vendored: new Map(),
    ...rules,
  });
}

test("expressions read / as OR, WITH as one licence, and brackets", () => {
  expect(parseExpression("MIT/Apache-2.0")).toEqual({
    op: "OR",
    parts: [{ id: "MIT" }, { id: "Apache-2.0" }],
  });
  expect(
    parseExpression("(Apache-2.0 WITH LLVM-exception OR MIT) AND Unicode-3.0"),
  ).toEqual({
    op: "AND",
    parts: [
      {
        op: "OR",
        parts: [{ id: "Apache-2.0 WITH LLVM-exception" }, { id: "MIT" }],
      },
      { id: "Unicode-3.0" },
    ],
  });
  expect(() => parseExpression("MIT OR")).toThrow(
    'cannot read the licence expression "MIT OR": it ends early',
  );
});

test("an OR takes the preferred licence whose text the crate ships, an AND takes all", () => {
  const expression = parseExpression("MIT OR Apache-2.0");
  expect(chooseLicences(expression, () => true)).toEqual({ taken: ["MIT"] });
  expect(chooseLicences(expression, (id) => id === "Apache-2.0")).toEqual({
    taken: ["Apache-2.0"],
  });
  expect(
    chooseLicences(parseExpression("Apache-2.0 AND ISC"), () => true),
  ).toEqual({ taken: ["Apache-2.0", "ISC"] });
  expect(
    chooseLicences(parseExpression("GPL-2.0-only OR MIT"), () => true),
  ).toEqual({ taken: ["MIT"] });
});

test("a copyleft or unlisted licence fails, naming the crate", () => {
  const { errors } = build([
    pkg({ name: "left", license: "GPL-3.0-only", files: { LICENSE: MIT } }),
    pkg({ name: "lesser", license: "LGPL-2.1-or-later" }),
    pkg({ name: "artistic", license: "Artistic-2.0 OR AGPL-3.0" }),
  ]);
  expect(errors).toEqual([
    "artistic 1.0.0 (Artistic-2.0 OR AGPL-3.0): Artistic-2.0 is not in the allowlist in scripts/third-party-notices.mjs; and AGPL-3.0 is copyleft and not accepted: a finding for the manager",
    "left 1.0.0 (GPL-3.0-only): GPL-3.0-only is copyleft and not accepted: a finding for the manager",
    "lesser 1.0.0 (LGPL-2.1-or-later): LGPL-2.1-or-later is copyleft and not accepted: a finding for the manager",
  ]);
});

test("a crate that ships no text of the licence taken fails unless it is settled by hand", () => {
  const bare = pkg({
    name: "bare",
    license: "MIT",
    authors: ["Ada <ada@example.com>"],
  });
  expect(build([bare]).errors).toEqual([
    "bare 1.0.0: takes MIT (MIT), but its package ships no MIT text; settle it by hand in SETTLED with a reason",
  ]);
  const settled = build([bare], {
    settled: new Map([["bare", { take: "MIT", reason: "checked by hand" }]]),
  });
  expect(settled.errors).toEqual([]);
  expect(settled.text).toContain(
    "bare 1.0.0: MIT\n    settled by hand: checked by hand\n",
  );
  expect(settled.text).toContain(
    "  bare 1.0.0: the standard MIT text\n      Authors named in its Cargo.toml: Ada\n",
  );
});

test("a hand settlement that is stale, unoffered or contradicted by a shipped text fails", () => {
  const { errors } = build(
    [
      pkg({ name: "ships", license: "MIT", files: { "LICENSE-MIT": MIT } }),
      pkg({ name: "other", license: "MIT" }),
    ],
    {
      settled: new Map([
        ["ships", { take: "MIT", reason: "r" }],
        ["other", { take: "Apache-2.0", reason: "r" }],
        ["gone", { take: "MIT", reason: "r" }],
      ]),
    },
  );
  expect(errors).toEqual([
    "other 1.0.0: settled by hand as Apache-2.0, which its licence MIT does not offer",
    "ships 1.0.0: settled by hand in scripts/third-party-notices.mjs, but it ships LICENSE-MIT; remove its entry",
    "SETTLED in scripts/third-party-notices.mjs names gone, which the runner does not link; remove its entry",
  ]);
});

test("a text is given once with every crate it covers and each crate's copyright lines", () => {
  const { text, errors } = build([
    pkg({
      name: "one",
      license: "MIT OR Apache-2.0",
      files: {
        "LICENSE-MIT": `Copyright (c) 2020 One\n\n${MIT}\n`,
        "LICENSE-APACHE": APACHE,
      },
    }),
    pkg({
      name: "two",
      license: "MIT",
      files: { LICENSE: `Copyright 2021 Two\n\n${MIT}` },
    }),
  ]);
  expect(errors).toEqual([]);
  expect(text).toContain("one 1.0.0: MIT (stated: MIT OR Apache-2.0)\n");
  expect(text.match(/Permission is hereby granted/g)).toHaveLength(1);
  expect(text).not.toContain("Version 2.0, January 2004");
  expect(text).toContain(
    "  one 1.0.0: LICENSE-MIT\n      Copyright (c) 2020 One\n  two 1.0.0: LICENSE\n      Copyright 2021 Two\n",
  );
});

test("copyright lines are split from the body, but not a template's placeholder", () => {
  expect(splitCopyright(`Copyright © 2017 IBM\n\n${APACHE}\n`)).toEqual({
    copyright: ["Copyright © 2017 IBM"],
    // The template's "Copyright [yyyy]" line stays in the body.
    body: APACHE,
  });
  expect(classifyText("LICENSE", `MIT License\n${MIT}\n${APACHE}`)).toBe("MIT");
  expect(classifyText("COPYING", "dual-licensed under the Unlicense")).toBe(
    "unknown",
  );
});

test("a licence file inside a crate fails until it is listed as included or left out", () => {
  const crate = pkg({
    name: "vendors",
    license: "MIT",
    files: {
      LICENSE: MIT,
      "third_party/zlib/LICENSE": "This software is provided 'as-is'",
      "tests/fonts/OFL.txt": "not a licence file name",
    },
  });
  expect(build([crate]).errors).toEqual([
    "vendors 1.0.0: third_party/zlib/LICENSE is a licence file inside the crate; list it in VENDORED as included or left out, with a reason",
  ]);
  const listed = build([crate], {
    vendored: new Map([
      [
        "vendors",
        { include: [{ path: "third_party/zlib/LICENSE", note: "its zlib" }] },
      ],
    ]),
  });
  expect(listed.errors).toEqual([]);
  expect(listed.text).toContain(
    "Text 2 (Zlib), for:\n  vendors 1.0.0: third_party/zlib/LICENSE\n      its zlib\n",
  );
});

test("the check names the first line where the committed file is out of date", () => {
  expect(firstDifference("a\nb\n", "a\nb\n")).toBeNull();
  expect(firstDifference("a\nb\n", "a\nc\nd\n")).toEqual({
    line: 2,
    committed: "b",
    expected: "c",
  });
});

test("the committed notices name no path of the machine that wrote them", () => {
  const notices = readFileSync(
    new URL(`../${NOTICES_FILE}`, import.meta.url),
    "utf8",
  );
  expect(notices).not.toMatch(/\/Users\/|\/home\/|\.cargo\/|node_modules/);
});

test("a crate under MPL-2.0 is listed with where its source is", () => {
  const { text, errors } = build([
    pkg({
      name: "option-ext",
      version: "0.2.0",
      license: "MPL-2.0",
      files: { "LICENSE.txt": "Mozilla Public License Version 2.0" },
    }),
  ]);
  expect(errors).toEqual([]);
  expect(text).toContain(
    "option-ext 0.2.0: MPL-2.0\n    used unmodified; its source, under the same licence:\n    https://crates.io/crates/option-ext/0.2.0\n",
  );
});
