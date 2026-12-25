import assert from "node:assert/strict";
import test from "node:test";
import { inspectRepository } from "./repository-checks.mjs";

test("accepts a documented repository with valid local links", () => {
  const files = new Map([
    ["README.md", "# Project\n[Docs](docs/README.md)\n"],
    ["docs/README.md", "# Documentation\n"],
  ]);
  assert.deepEqual(inspectRepository(files), []);
});

test("rejects tracked local-only material", () => {
  const files = new Map([
    ["README.md", "# Project\n"],
    [".local/notes.md", "private"],
  ]);
  assert.ok(inspectRepository(files).some((issue) => issue.includes("Private path")));
});

test("rejects credential files while allowing safe environment examples", () => {
  for (const name of [".env", ".env.production", ".dev.vars", "config/server.key"]) {
    const files = new Map([["README.md", "# Project\n"], [name, ""]]);
    assert.ok(inspectRepository(files).some((issue) => issue.includes("Private path")), name);
  }
  assert.deepEqual(inspectRepository(new Map([
    ["README.md", "# Project\n"], [".env.example", "PORT=8080\n"],
  ])), []);
});

test("requires an ownership README in each tracked directory", () => {
  const files = new Map([
    ["README.md", "# Project\n"], ["src/module/file.rs", ""],
  ]);
  const issues = inspectRepository(files);
  assert.ok(issues.some((issue) => issue.includes("src/README.md")));
  assert.ok(issues.some((issue) => issue.includes("src/module/README.md")));
});

test("rejects broken, private and escaping documentation links", () => {
  for (const target of ["missing.md", ".local/notes.md", "../outside.md", "%ZZ"]) {
    const files = new Map([["README.md", `# Project\n[Link](${target})\n`]]);
    assert.ok(inspectRepository(files).length > 0, target);
  }
});

test("ignores fenced examples and external links", () => {
  const files = new Map([["README.md", [
    "# Project",
    "[External](https://example.com/) and [section](#project)",
    "```md",
    "[Example](not-a-real-file.md)",
    "```",
  ].join("\n")]]);
  assert.deepEqual(inspectRepository(files), []);
});

test("checks local reference-link definitions", () => {
  const files = new Map([["README.md", "# Project\n[Guide][g]\n\n[g]: missing.md\n"]]);
  assert.ok(inspectRepository(files).some((issue) => issue.includes("Broken link")));
});

test("accepts a link to the repository root directory", () => {
  const files = new Map([["README.md", "# Project\n[Root](./)\n"]]);
  assert.deepEqual(inspectRepository(files), []);
});

test("does not require a metadata README that would override the project overview", () => {
  const files = new Map([
    ["README.md", "# Project\n"],
    [".github/automation.md", "# Automation\n"],
  ]);
  assert.deepEqual(inspectRepository(files), []);
});

test("rejects a metadata README that shadows the root project overview", () => {
  const files = new Map([
    ["README.md", "# Project\n"],
    [".github/README.md", "# Automation\n"],
  ]);
  assert.ok(inspectRepository(files).some((issue) => issue.includes("repository overview")));
});

test("requires docs package ownership without rendered READMEs in framework directories", () => {
  const files = new Map([
    ["README.md", "# Project\n"],
    ["docs/README.md", "# Documentation\n"],
    ["docs/src/content/docs/index.mdx", "---\ntitle: Documentation\n---\n"],
    ["docs/src/styles/custom.css", ""],
    ["docs/tests/site.spec.ts", ""],
  ]);
  assert.deepEqual(inspectRepository(files), []);
  files.delete("docs/README.md");
  assert.ok(inspectRepository(files).some((issue) => issue.includes("docs/README.md")));
});

test("leaves authored website routes to built-site validation, not filesystem heuristics", () => {
  const files = new Map([
    ["README.md", "# Project\n"],
    ["docs/README.md", "# Documentation\n"],
    ["docs/src/content/docs/index.md", "---\ntitle: Documentation\n---\n[Status](./status/)\n"],
  ]);
  assert.deepEqual(inspectRepository(files), []);
});

test("website framework exceptions never permit private tracked content", () => {
  const files = new Map([
    ["README.md", "# Project\n"],
    ["docs/README.md", "# Documentation\n"],
    ["docs/src/content/docs/.local/secret.md", "private"],
  ]);
  assert.ok(inspectRepository(files).some((issue) => issue.includes("Private path")));
});
