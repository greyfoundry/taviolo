import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import { parseDocument } from "yaml";

const directory = new URL("../.github/workflows/", import.meta.url);

function workflows() {
  assert.ok(fs.existsSync(directory), "required CI/security workflows do not exist");
  return fs.readdirSync(directory).filter((file) => /\.ya?ml$/.test(file)).map((file) => {
    const document = parseDocument(fs.readFileSync(new URL(file, directory), "utf8"));
    assert.deepEqual(document.errors, [], `${file}: invalid YAML`);
    return [file, document.toJS()];
  });
}

test("CI, dependency review and CodeQL workflows exist", () => {
  const names = workflows().map(([file]) => file);
  for (const name of ["ci.yml", "dependency-review.yml", "codeql.yml"]) {
    assert.ok(names.includes(name), `${name} is missing`);
  }
});

test("workflows use bounded hosted jobs and unprivileged triggers", () => {
  for (const [file, workflow] of workflows()) {
    const triggers = Object.keys(workflow.on);
    assert.ok(triggers.length > 0, file);
    for (const trigger of triggers) {
      assert.ok(["push", "pull_request", "workflow_dispatch", "schedule", "merge_group"].includes(trigger), `${file}: ${trigger}`);
    }
    assert.equal(workflow.permissions.contents, "read", `${file}: default token scope`);
    for (const [name, job] of Object.entries(workflow.jobs)) {
      assert.equal(job["runs-on"], "ubuntu-latest", `${file}/${name}: runner`);
      assert.ok(job["timeout-minutes"] > 0 && job["timeout-minutes"] <= 30, `${file}/${name}: timeout`);
      for (const [scope, permission] of Object.entries(job.permissions ?? {})) {
        if (permission !== "write") continue;
        assert.equal(scope, "security-events", `${file}/${name}: unnecessary write scope`);
        assert.ok(["workflow-security", "analyze"].includes(name), `${file}/${name}: privileged job`);
      }
    }
  }
});

test("actions are immutable and shell scripts do not interpolate event expressions", () => {
  for (const [file, workflow] of workflows()) {
    for (const job of Object.values(workflow.jobs)) {
      for (const step of job.steps ?? []) {
        if (step.uses) assert.match(step.uses, /^[\w./-]+@[a-f0-9]{40}$/, `${file}: ${step.uses}`);
        if (step.run) assert.doesNotMatch(step.run, /\$\{\{/, `${file}: unsafe shell interpolation`);
        if (step.uses?.startsWith("actions/checkout@")) {
          assert.equal(step.with?.["persist-credentials"], false, `${file}: persisted checkout credential`);
        }
      }
    }
  }
});
