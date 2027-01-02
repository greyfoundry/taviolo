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
      if (file === "ci.yml" && name === "runtime-ownership") {
        assert.equal(job["runs-on"], "${{ matrix.os }}", `${file}/${name}: runner`);
        assert.deepEqual(job.strategy.matrix.os, ["ubuntu-latest", "windows-latest"]);
        assert.equal(job["timeout-minutes"], "${{ matrix.os == 'windows-latest' && 60 || 20 }}", `${file}/${name}: timeout`);
      } else {
        assert.equal(job["runs-on"], "ubuntu-latest", `${file}/${name}: runner`);
        assert.ok(job["timeout-minutes"] > 0 && job["timeout-minutes"] <= 30, `${file}/${name}: timeout`);
      }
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

test("the static client has frozen tooling and mandatory pinned browser acceptance", () => {
  const workflow = new Map(workflows()).get("docs-check.yml");
  const commands = workflow.jobs.docs.steps.map(step => step.run ?? "");
  assert.ok(commands.includes("pnpm --dir clients/web install --frozen-lockfile --ignore-scripts"));
  assert.ok(commands.includes("pnpm --dir clients/web test:browser"));
  assert.ok(workflow.jobs.docs.steps.every(step => step["continue-on-error"] === undefined));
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

test("production Pages URL metadata is canonicalized before build and browser validation", () => {
  const job = new Map(workflows()).get("docs-deploy.yml").jobs.build;
  const requireCanonical = candidate => {
    const index = candidate.steps.findIndex(step => step.id === "canonical_pages");
    assert.ok(index >= 0, "missing secure Pages URL resolution");
    const resolver = candidate.steps[index];
    assert.equal(resolver.if, undefined);
    assert.equal(resolver["continue-on-error"], undefined);
    assert.equal(resolver.env.PAGES_BASE_URL, "${{ steps.pages.outputs.base_url }}");
    assert.match(resolver.run, /pagesSiteUrl/);
    assert.match(resolver.run, /process\.env\.GITHUB_REPOSITORY/);
    assert.match(resolver.run, /process\.env\.GITHUB_OUTPUT/);
    for (const command of ["pnpm --dir docs build", "pnpm --dir docs test:browser"]) {
      const consumerIndex = candidate.steps.findIndex(step => step.run?.trim() === command);
      assert.ok(consumerIndex > index, "URL resolution must precede every production consumer");
      assert.equal(candidate.steps[consumerIndex].env.DOCS_SITE, "${{ steps.canonical_pages.outputs.site }}");
    }
  };
  requireCanonical(job);
  for (const change of ["missing", "conditional", "raw-build", "raw-browser", "late"]) {
    const candidate = structuredClone(job);
    const resolver = candidate.steps.find(step => step.id === "canonical_pages");
    if (change === "missing") candidate.steps = candidate.steps.filter(step => step !== resolver);
    if (change === "conditional") resolver.if = "false";
    if (change === "raw-build" || change === "raw-browser") {
      const command = change === "raw-build" ? "pnpm --dir docs build" : "pnpm --dir docs test:browser";
      candidate.steps.find(step => step.run?.trim() === command).env.DOCS_SITE = "${{ steps.pages.outputs.base_url }}";
    }
    if (change === "late") {
      candidate.steps = candidate.steps.filter(step => step !== resolver);
      candidate.steps.push(resolver);
    }
    assert.throws(() => requireCanonical(candidate), undefined, change);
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

test("runtime ownership has exact platform and mandatory Windows link gates", () => {
  const workflow = new Map(workflows()).get("ci.yml");
  assert.ok(Object.hasOwn(workflow.on, "pull_request"));
  assert.ok(!workflow.on.pull_request?.paths);
  const job = workflow.jobs["runtime-ownership"];
  assert.ok(job, "runtime-ownership job is missing");
  assert.equal(job.if, undefined);
  assert.equal(job["runs-on"], "${{ matrix.os }}");
  assert.deepEqual(job.strategy, {
    "fail-fast": false,
    matrix: { os: ["ubuntu-latest", "windows-latest"] },
  });
  assert.equal(job["timeout-minutes"], "${{ matrix.os == 'windows-latest' && 60 || 20 }}");
  assert.equal(job["continue-on-error"], undefined);
  assert.equal(job.environment, undefined);
  assert.ok(Object.values(job.permissions ?? {}).every(value => value === "read"));
  const commands = job.steps.map(step => step.run ?? "").join("\n");
  assert.ok(commands.includes("rustup toolchain install --no-self-update"));
  assert.ok(commands.includes("cargo fetch --locked"));
  assert.ok(commands.indexOf("cargo fetch --locked") < commands.indexOf("cargo clippy"));
  assert.ok(commands.includes("cargo clippy -p taviolo-runtime --all-targets --locked --offline -- -D warnings"));
  assert.ok(commands.includes("cargo test -p taviolo-runtime --locked --offline"));
  const link = job.steps.find(step => step.name === "Require the Windows file-symlink rejection fixture");
  assert.equal(link?.if, "runner.os == 'Windows'");
  assert.equal(link.shell, "pwsh");
  const command = "cargo test -p taviolo-runtime --test state_authority --locked --offline -- --ignored --exact windows_file_symlink_is_rejected";
  const sourceCommand = "cargo test -p taviolo-runtime --test acquisition_admission --locked --offline -- --ignored --exact windows_source_key_symlink_is_rejected";
  const contentCommand = "cargo test -p taviolo-runtime --test content_recovery --locked --offline -- --ignored --exact windows_native_content_symlink_is_rejected";
  assert.equal(link.run, [
    `$cases = ${command} --list`,
    "if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }",
    "if (@($cases | Where-Object { $_ -eq 'windows_file_symlink_is_rejected: test' }).Count -ne 1) {",
    "  throw 'Expected exactly one Windows file-symlink test'",
    "}",
    command,
    "if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }",
    `$sourceCases = ${sourceCommand} --list`,
    "if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }",
    "if (@($sourceCases | Where-Object { $_ -eq 'windows_source_key_symlink_is_rejected: test' }).Count -ne 1) {",
    "  throw 'Expected exactly one acquisition-key symlink test'",
    "}",
    sourceCommand,
    "if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }",
    `$contentCases = ${contentCommand} --list`,
    "if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }",
    "if (@($contentCases | Where-Object { $_ -eq 'windows_native_content_symlink_is_rejected: test' }).Count -ne 1) {",
    "  throw 'Expected exactly one native content symlink test'",
    "}",
    contentCommand,
    "exit $LASTEXITCODE",
    "",
  ].join("\n"));
  assert.ok(job.steps.every(step => step["continue-on-error"] === undefined));
});

test("runtime CI cannot narrow away native, bootstrap or owner lifecycle tests", () => {
  const workflow = new Map(workflows()).get("ci.yml");
  const job = workflow.jobs["runtime-ownership"];
  const command = "cargo test -p taviolo-runtime --locked --offline";
  const assertCompleteSuite = (candidate) => {
    const step = candidate.steps.find(step => step.run?.trim() === command);
    assert.ok(step, "runtime CI must run the complete package suite");
    assert.equal(step.if, undefined);
    assert.equal(step["continue-on-error"], undefined);
  };
  assertCompleteSuite(job);
  for (const filter of [
    " --test sqlite_contract",
    " --test database_bootstrap",
    " --test state_authority",
    " --lib",
    " -- --ignored",
  ]) {
    const narrowed = structuredClone(job);
    narrowed.steps.find(step => step.run?.trim() === command).run += filter;
    assert.throws(() => assertCompleteSuite(narrowed), /complete package suite/, filter);
  }
});

test("pure core, offline composition and API run complete unprivileged suites on both platforms", () => {
  const job = new Map(workflows()).get("ci.yml").jobs["runtime-ownership"];
  const commands = [
    "cargo clippy -p taviolo --all-targets --locked --offline -- -D warnings",
    "cargo test -p taviolo-core --all-targets --locked --offline",
    "cargo test -p taviolo --locked --offline",
    "cargo test -p taviolo-api --locked --offline",
  ];
  const requireComplete = (candidate) => {
    for (const command of commands) {
      const step = candidate.steps.find(step => step.run?.trim() === command);
      assert.ok(step, "complete core/composition/API OS command is missing, narrowed or combined");
      assert.equal(step.if, undefined);
      assert.equal(step["continue-on-error"], undefined);
    }
  };
  requireComplete(job);
  for (const target of [1, 2, 3]) {
    for (const change of ["missing", "conditional", "ignored-only", "tolerated", "combined"]) {
      const candidate = structuredClone(job);
      const step = candidate.steps.find(step => step.run?.trim() === commands[target]);
      if (change === "missing") candidate.steps = candidate.steps.filter(item => item !== step);
      if (change === "conditional") step.if = "false";
      if (change === "ignored-only") step.run = step.run.trimEnd() + " -- --ignored\n";
      if (change === "tolerated") step["continue-on-error"] = true;
      if (change === "combined") {
        candidate.steps = candidate.steps.filter(item => item.run?.trim() !== commands[0]);
        step.run = commands.join("\n") + "\n";
      }
      assert.throws(() => requireComplete(candidate), undefined, change);
    }
  }
});

test("Windows offline composition retains uncaptured panic diagnostics without narrowing its suite", () => {
  const job = new Map(workflows()).get("ci.yml").jobs["runtime-ownership"];
  const step = job.steps.find(step => step.name === "Test offline composition");
  assert.ok(step, "offline composition step is missing");
  assert.equal(step.run, "cargo test -p taviolo --locked --offline");
  assert.equal(step.if, undefined);
  assert.equal(step["continue-on-error"], undefined);
  assert.deepEqual(step.env, {
    RUST_BACKTRACE: "${{ runner.os == 'Windows' && '1' || '0' }}",
    RUST_TEST_NOCAPTURE: "${{ runner.os == 'Windows' && '1' || '0' }}",
  });
});
