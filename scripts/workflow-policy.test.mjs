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
        if (file === "docs-deploy.yml" && name === "deploy") {
          assert.ok(["pages", "id-token"].includes(scope), `${file}/${name}: unnecessary deployment scope`);
          assert.equal(job.environment.name, "github-pages");
          assert.equal(job.needs, "build");
          continue;
        }
        assert.equal(scope, "security-events", `${file}/${name}: unnecessary write scope`);
        assert.ok(["workflow-security", "analyze"].includes(name), `${file}/${name}: privileged job`);
      }
    }
  }
});

test("documentation validation is always available on PRs without deployment authority", () => {
  const workflow = new Map(workflows()).get("docs-check.yml");
  assert.ok(workflow, "docs-check.yml is missing");
  assert.ok(Object.hasOwn(workflow.on, "pull_request"));
  assert.ok(!workflow.on.pull_request?.paths, "required PR validation must not stay pending on unrelated paths");
  for (const job of Object.values(workflow.jobs)) {
    assert.equal(job.environment, undefined);
    assert.ok(Object.values(job.permissions ?? {}).every((value) => value === "read"));
    assert.ok(job.steps.some((step) => step.run?.includes("test:browser")));
    assert.ok(job.steps.some((step) => step.run?.includes("peers check")));
  }
});

test("production docs require main, successful validation and an isolated deploy job", () => {
  const workflow = new Map(workflows()).get("docs-deploy.yml");
  assert.ok(workflow, "docs-deploy.yml is missing");
  assert.deepEqual(Object.keys(workflow.on).sort(), ["push", "workflow_dispatch"]);
  assert.deepEqual(workflow.on.push.branches, ["main"]);
  assert.ok(workflow.on.push.paths.includes("docs/**"));
  assert.equal(workflow.concurrency["cancel-in-progress"], false);
  const { build, deploy } = workflow.jobs;
  assert.match(build.steps[0].run, /GITHUB_REF/);
  assert.match(build.steps[0].run, /refs\/heads\/main/);
  assert.match(build.steps[0].run, /exit 1/);
  assert.ok(Object.values(build.permissions).every((value) => value === "read"));
  assert.ok(build.steps.some((step) => step.run?.includes("test:browser")));
  assert.ok(build.steps.some((step) => step.run?.includes("peers check")));
  const upload = build.steps.find((step) => step.uses?.startsWith("actions/upload-pages-artifact@"));
  assert.equal(upload?.with.path, "docs/dist");
  assert.equal(deploy.if, "github.ref == 'refs/heads/main'");
  assert.equal(deploy.needs, "build");
  assert.equal(deploy.environment.name, "github-pages");
  assert.deepEqual(deploy.permissions, { pages: "write", "id-token": "write" });
  assert.ok(!deploy.steps.some((step) => step.uses?.startsWith("actions/checkout@")));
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

test("required repository CI validates the pinned Rust library and its dependency boundary", () => {
  const workflow = new Map(workflows()).get("ci.yml");
  const commands = workflow.jobs.checks.steps.map((step) => step.run ?? "").join("\n");
  for (const command of [
    "rustup toolchain install --no-self-update",
    "rustup show",
    "cargo fetch --locked",
    "cargo fmt --all -- --check",
    "cargo clippy --workspace --all-targets --locked --offline -- -D warnings",
    "cargo test --workspace --all-targets --locked --offline",
    "cargo test --workspace --doc --locked --offline",
    "cargo tree -p taviolo-core --prefix none --locked --offline",
  ]) {
    assert.ok(commands.includes(command), `${command}: missing Rust gate`);
  }
  assert.ok(commands.indexOf("cargo fetch --locked") < commands.indexOf("cargo clippy"));
});

test("CodeQL scans actual Rust sources alongside Actions and JavaScript", () => {
  const workflow = new Map(workflows()).get("codeql.yml");
  const { language } = workflow.jobs.analyze.strategy.matrix;
  for (const name of ["actions", "javascript-typescript", "rust"]) {
    assert.ok(language.includes(name), `${name}: missing analysis`);
  }
});
