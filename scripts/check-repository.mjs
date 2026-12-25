import { execFileSync } from "node:child_process";
import { inspectRepository } from "./repository-checks.mjs";

const tracked = execFileSync("git", ["ls-files", "--stage", "-z"], { encoding: "utf8" })
  .split("\0").filter(Boolean);
const files = new Map();
const issues = [];
for (const entry of tracked) {
  const metadata = entry.match(/^([0-7]{6}) ((?:[a-f0-9]{40}|[a-f0-9]{64})) ([0-3])\t([\s\S]+)$/);
  if (!metadata) {
    issues.push("Invalid Git-index metadata");
    continue;
  }
  const [, mode, object, stage, file] = metadata;
  if (stage !== "0" || !["100644", "100755"].includes(mode)) {
    issues.push(`Unsupported tracked file type: ${file}`);
    continue;
  }
  let text = "";
  if (file.endsWith(".md")) {
    const size = Number(execFileSync("git", ["cat-file", "-s", object], { encoding: "utf8" }).trim());
    if (!Number.isSafeInteger(size) || size > 1024 * 1024) {
      issues.push(`Markdown exceeds the repository-check limit: ${file}`);
      continue;
    }
    text = execFileSync("git", ["cat-file", "blob", object], { encoding: "utf8", maxBuffer: 1024 * 1024 + 1024 });
  }
  files.set(file, text);
}
issues.push(...inspectRepository(files));
if (issues.length > 0) {
  for (const issue of issues) console.error(issue);
  process.exitCode = 1;
} else {
  console.log(`Repository checks passed for ${tracked.length} tracked files.`);
}
