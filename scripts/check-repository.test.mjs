import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const command = fileURLToPath(new URL("./check-repository.mjs", import.meta.url));

function fixture(run) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "taviolo-repository-check-"));
  const git = (args, options = {}) => execFileSync("git", args, {
    cwd: directory, encoding: "utf8", ...options,
  }).trim();
  try {
    git(["init", "-q", "-b", "main"]);
    fs.writeFileSync(path.join(directory, "README.md"), "# Project\n");
    git(["add", "--", "README.md"]);
    run({ directory, git });
  } finally {
    fs.rmSync(directory, { recursive: true, force: true });
  }
}

test("checks the indexed snapshot instead of reopening working-tree paths", () => {
  fixture(({ directory }) => {
    fs.writeFileSync(path.join(directory, "README.md"), "# Project\n[Broken](missing.md)\n");
    const result = spawnSync(process.execPath, [command], { cwd: directory, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
  });
});

test("rejects symbolic-link index entries without reading their filesystem target", () => {
  fixture(({ directory, git }) => {
    const object = git(["hash-object", "-w", "--stdin"], { input: "README.md" });
    git(["update-index", "--add", "--cacheinfo", `120000,${object},linked-document`]);
    const result = spawnSync(process.execPath, [command], { cwd: directory, encoding: "utf8" });
    assert.equal(result.status, 1);
    assert.match(result.stderr, /Unsupported tracked file type/);
  });
});

test("migration bytes remain LF with Windows checkout conversion", () => {
  const attributes = fs.readFileSync(new URL("../.gitattributes", import.meta.url));
  for (const filename of ["0001_database_identity.sql", "0002_local_authority.sql", "0003_local_profiles.sql", "0004_password_credentials.sql", "0005_local_sessions.sql"]) {
    const relative = `crates/taviolo-runtime/migrations/${filename}`;
    const migration = fs.readFileSync(new URL(`../${relative}`, import.meta.url));
    assert.equal(migration.includes(13), false, "embedded migration must use LF");
    fixture(({ directory, git }) => {
      git(["config", "core.autocrlf", "true"]);
      fs.writeFileSync(path.join(directory, ".gitattributes"), attributes);
      const target = path.join(directory, relative);
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(target, migration);
      git(["add", "--", ".gitattributes", relative]);
      fs.unlinkSync(target);
      git(["checkout-index", "--force", "--", relative]);
      assert.deepEqual(fs.readFileSync(target), migration);

      fs.writeFileSync(path.join(directory, ".gitattributes"), "");
      git(["add", "--", ".gitattributes"]);
      fs.unlinkSync(target);
      git(["checkout-index", "--force", "--", relative]);
      assert.notDeepEqual(fs.readFileSync(target), migration, "fixture must detect missing LF policy");
    });
  }
});
