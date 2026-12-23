import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  checkSteps,
  childTracker,
  missingRunners,
  RUNNER_BINARIES,
  runCommand,
  runSteps,
  selectSteps,
  suiteTotals,
  targetDirectory,
  vitestCounts,
  vitestSummary,
} from "./check.mjs";

// The example's runner crate is a Cargo workspace of its own with a committed Cargo.lock,
// and it depends on the repository's crates by path. Without --locked, a cargo command
// that resolves it rewrites that lock when one of those crates changes (its version or
// its dependencies) and still passes, leaving the check green with a modified tracked
// file. cargo fmt does not resolve dependencies, so it needs no flag.

const MANIFEST = "examples/native/native/Cargo.toml";

/** The command of every step `pnpm check` runs, keyed by step name. */
function commands() {
  return new Map(
    checkSteps({ environment: {} }).map((step) => [
      step.name,
      step.command ?? [],
    ]),
  );
}

test("pnpm check runs scripts/check.mjs and nothing else", () => {
  const { scripts } = JSON.parse(
    readFileSync(new URL("../package.json", import.meta.url), "utf8"),
  );
  expect(scripts.check).toBe("node scripts/check.mjs");
});

test("pnpm check runs cargo on the example's runner crate with --locked, so a stale Cargo.lock fails it instead of being rewritten", () => {
  const resolving = [...commands().values()].filter(
    (words) =>
      words[0] === "cargo" && words.includes(MANIFEST) && words[1] !== "fmt",
  );
  expect(resolving.map((words) => words[1])).toEqual(["clippy", "test"]);
  for (const words of resolving) {
    expect(words).toContain("--locked");
    expect(words).toContain("--offline");
  }
});

test("pnpm check documents the workspace, private items included, so the rustdoc lints in Cargo.toml fail it on a broken doc link", () => {
  const doc = [...commands().values()].filter(
    (words) => words[0] === "cargo" && words[1] === "doc",
  );
  expect(doc).toEqual([
    ["cargo", "doc", "--workspace", "--no-deps", "--document-private-items"],
  ]);
  const manifest = readFileSync(
    new URL("../Cargo.toml", import.meta.url),
    "utf8",
  );
  expect(manifest).toMatch(
    /\[workspace\.lints\.rustdoc\][^[]*broken_intra_doc_links = "deny"/,
  );
});

test("pnpm check keeps every step the old && chain ran", () => {
  const all = [...commands().values()].map((words) => words.join(" "));
  expect(all).toEqual(
    expect.arrayContaining([
      "node scripts/check-repo.mjs",
      "node scripts/third-party-notices.mjs --check",
      "pnpm build",
      "cargo fmt --all --check",
      "cargo clippy --workspace --all-targets --all-features -- -D warnings",
      "cargo clippy --workspace -- -D warnings",
      "cargo clippy -p dekto-gpui --tests -- -D warnings",
      `cargo fmt --manifest-path ${MANIFEST} --check`,
      "biome check --error-on-warnings .",
      "node scripts/check-directives.mjs",
      "pnpm -r typecheck",
      "vitest run",
    ]),
  );
  // `cargo test --workspace --all-features` is split in two: the build of every test
  // target, whose binaries the check runs itself, and the doctests.
  const steps = commands();
  expect(steps.get("rust:build-tests")?.slice(0, 5)).toEqual([
    "cargo",
    "test",
    "--workspace",
    "--all-features",
    "--no-run",
  ]);
  expect(steps.get("rust:doctests")).toEqual([
    "cargo",
    "test",
    "--workspace",
    "--all-features",
    "--doc",
  ]);
});

test("vitest waits for the Rust test build, which links the runners its real-runner tests start", () => {
  const vitest = checkSteps({ environment: {} }).find(
    (step) => step.name === "vitest",
  );
  expect(vitest?.needs).toEqual(
    expect.arrayContaining(["build", "rust:build-tests"]),
  );
  // After the Rust test binaries, not beside them, and whether or not they pass.
  expect(vitest?.after).toEqual(["rust:tests"]);
  expect(vitest?.env?.npm_lifecycle_event).toBe("check");
  for (const file of [
    "../packages/dekto-cli/src/real-runner.test-helper.ts",
    "../packages/dekto-cli/src/package-real.test.ts",
  ]) {
    const source = readFileSync(new URL(file, import.meta.url), "utf8");
    expect(
      RUNNER_BINARIES.some((name) => source.includes(`"debug/${name}"`)),
    ).toBe(true);
  }
});

test("vitest fails, rather than letting the real-runner tests skip, when the test build left no runners", () => {
  expect(missingRunners("/nonexistent-target")).toEqual([
    "/nonexistent-target/debug/dekto-runner",
    "/nonexistent-target/debug/dekto-runner-headless",
  ]);
});

test("the steps that read what pnpm build writes wait for it", () => {
  const steps = new Map(
    checkSteps({ environment: {} }).map((step) => [step.name, step]),
  );
  for (const name of ["directives", "typecheck", "vitest"])
    expect(steps.get(name)?.needs, name).toContain("build");
});

test("cargo lanes on one target directory share its lock, and the test build, the lints and the example's workspace each have their own directory", () => {
  const steps = checkSteps({
    environment: { CARGO_TARGET_DIR: "/tmp/shared" },
  });
  const byName = new Map(steps.map((step) => [step.name, step]));
  const lockOf = (name) => byName.get(name)?.lock;
  const targetOf = (name) =>
    byName.get(name)?.env?.CARGO_TARGET_DIR ?? "/tmp/shared";
  expect(lockOf("rust:build-tests")).toBe("cargo:/tmp/shared");
  expect(lockOf("rust:doctests")).toBe("cargo:/tmp/shared");
  // vitest finds the runners where the test build left them.
  expect(targetOf("rust:build-tests")).toBe("/tmp/shared");
  for (const name of [
    "rust:clippy",
    "rust:clippy-lib",
    "rust:clippy-gpui-tests",
    "rust:doc",
  ]) {
    expect(lockOf(name)).toBe("cargo:/tmp/shared/lint");
    expect(targetOf(name)).toBe("/tmp/shared/lint");
  }
  for (const name of ["native:clippy", "native:test"]) {
    expect(lockOf(name)).toBe("cargo:/tmp/shared/native");
    expect(targetOf(name)).toBe("/tmp/shared/native");
  }
  // Every cargo command that builds names a lock, so none waits on cargo's own.
  for (const step of steps)
    if (step.command?.[0] === "cargo" && step.command[1] !== "fmt")
      expect(step.lock, step.name).toBeDefined();
  expect(targetDirectory({ CARGO_TARGET_DIR: "/tmp/shared" })).toBe(
    "/tmp/shared",
  );
});

test("lints, docs and the example run at utility QoS; the test builds and both test suites do not", () => {
  const steps = new Map(
    checkSteps({ environment: {} }).map((step) => [step.name, step]),
  );
  const foreground = ["rust:build-tests", "rust:tests", "build", "vitest"];
  for (const [name, step] of steps)
    expect(step.background ?? false, name).toBe(!foreground.includes(name));
});

/** Steps whose outcome is fixed, recording when each started and ended. */
function scripted(outcomes) {
  const events = [];
  const pending = new Map();
  return {
    events,
    finish(name) {
      events.push(`end ${name}`);
      pending.get(name)?.({ ok: outcomes[name] ?? true, output: name });
    },
    execute(step) {
      events.push(`start ${step.name}`);
      return new Promise((resolve) => pending.set(step.name, resolve));
    },
  };
}

/** Runs the steps, finishing each running one in turn, until all have reports. */
async function drive(steps, outcomes) {
  const script = scripted(outcomes);
  const done = runSteps(steps, {
    execute: (step) => script.execute(step),
    track: () => () => {},
  });
  const finished = new Set();
  for (let round = 0; round < steps.length * 2; round++) {
    await new Promise((resolve) => setImmediate(resolve));
    const next = script.events
      .filter((event) => event.startsWith("start "))
      .map((event) => event.slice(6))
      .find((name) => !finished.has(name));
    if (!next) break;
    finished.add(next);
    script.finish(next);
  }
  return { reports: await done, events: script.events };
}

test("a failed step fails the run and skips what needs it, while independent steps still run", async () => {
  const { reports } = await drive(
    [
      { name: "build" },
      { name: "tests", needs: ["build"] },
      { name: "after-tests", needs: ["tests"] },
      { name: "lint" },
    ],
    { build: false },
  );
  expect(reports.get("build")?.status).toBe("failed");
  expect(reports.get("tests")?.status).toBe("skipped");
  expect(reports.get("after-tests")?.status).toBe("skipped");
  expect(reports.get("lint")?.status).toBe("passed");
});

test("steps on one lock never overlap and start in the order listed", async () => {
  const { events } = await drive(
    [
      { name: "first", lock: "cargo" },
      { name: "free" },
      { name: "second", lock: "cargo" },
    ],
    {},
  );
  expect(events.indexOf("start second")).toBeGreaterThan(
    events.indexOf("end first"),
  );
  expect(events.indexOf("start free")).toBeLessThan(
    events.indexOf("end first"),
  );
});

test("a step that comes after another waits for it to end, and still runs when it fails", async () => {
  const { reports, events } = await drive(
    [{ name: "rust" }, { name: "ts", after: ["rust", "not-in-this-run"] }],
    { rust: false },
  );
  expect(events.indexOf("start ts")).toBeGreaterThan(
    events.indexOf("end rust"),
  );
  expect(reports.get("ts")?.status).toBe("passed");
});

test("a step that throws counts as failed", async () => {
  const reports = await runSteps([{ name: "broken" }], {
    execute: () => Promise.reject(new Error("no such program")),
    track: () => () => {},
  });
  expect(reports.get("broken")?.status).toBe("failed");
  expect(reports.get("broken")?.outcome?.output).toContain("no such program");
});

test("a step naming a need that does not exist is refused", () => {
  expect(() =>
    runSteps([{ name: "a", needs: ["missing"] }], {
      execute: async () => ({ ok: true, output: "" }),
      track: () => () => {},
    }),
  ).toThrow(/missing/);
});

test("selecting a step brings the steps it needs", () => {
  const names = selectSteps(checkSteps({ environment: {} }), ["vitest"]).map(
    (step) => step.name,
  );
  expect(names.sort()).toEqual(["build", "rust:build-tests", "vitest"]);
  expect(() => selectSteps(checkSteps({ environment: {} }), ["nope"])).toThrow(
    /unknown step nope/,
  );
});

test("vitest's counts are read from its colored summary", () => {
  expect(
    vitestSummary(
      " \x1b[2mTest Files \x1b[22m \x1b[1m\x1b[32m152 passed\x1b[39m\x1b[22m\x1b[90m (152)\x1b[39m\n\x1b[2m      Tests \x1b[22m \x1b[1m\x1b[32m9450 passed\x1b[39m\x1b[22m\x1b[90m (9450)\x1b[39m\n",
    ),
  ).toBe("Test Files 152 passed (152), Tests 9450 passed (9450)");
});

test("vitest's counts include failures and skips", () => {
  expect(
    vitestCounts(
      "      Tests  2 failed | 9460 passed | 3 skipped (9465)\n   Start at  10:00:00\n",
    ),
  ).toEqual({ passed: 9460, failed: 2, ignored: 3 });
});

test("each suite's totals add up the steps that ran it, as the old single cargo test reported them", () => {
  const steps = checkSteps({ environment: {} });
  const totals = suiteTotals(
    steps,
    new Map([
      [
        "rust:tests",
        {
          outcome: {
            ok: true,
            output: "",
            counts: { passed: 3955, failed: 0, ignored: 9 },
          },
        },
      ],
      [
        "native:test",
        {
          outcome: {
            ok: true,
            output:
              "test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n",
          },
        },
      ],
      [
        "vitest",
        { outcome: { ok: true, output: "      Tests  9466 passed (9466)\n" } },
      ],
    ]),
  );
  expect(totals.get("Rust")).toEqual({
    passed: 3966,
    failed: 0,
    ignored: 9,
    steps: ["rust:tests", "native:test"],
  });
  expect(totals.get("TypeScript")?.passed).toBe(9466);
});

test("an interrupt stops each step's whole process tree, and anything started after it", async () => {
  const tracker = childTracker({ graceMs: 60_000 });
  const context = { track: tracker.track, outcomeOf: () => undefined };
  let grandchild = 0;
  const running = runCommand(["sh", "-c", "sleep 300 & echo $!; wait"], {
    ...context,
    track: (child) => {
      child.stdout?.once("data", (text) => {
        grandchild = Number(String(text).trim());
        tracker.stop("SIGINT");
      });
      return tracker.track(child);
    },
  });
  // The shell's background sleep holds the step's stdout open, so the command ends
  // only once the sleep has exited too: without the group signal this waits five minutes
  // and the test times out.
  const result = await running;
  expect(result.ok).toBe(false);
  expect(grandchild).toBeGreaterThan(0);
  const late = await runCommand(["sleep", "60"], context);
  expect(late.ok).toBe(false);
  expect(tracker.stopped()).toBe(true);
});
