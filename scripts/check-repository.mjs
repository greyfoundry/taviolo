import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { inspectRepository } from "./repository-checks.mjs";

const tracked = execFileSync("git", ["ls-files", "-z"], { encoding: "utf8" })
  .split("\0").filter(Boolean);
const files = new Map();
const issues = [];
for (const file of tracked) {
  const stat = fs.lstatSync(file);
  if (!stat.isFile() || stat.isSymbolicLink()) {
    issues.push(`Unsupported tracked file type: ${file}`);
    continue;
  }
  if (file.endsWith(".md") && stat.size > 1024 * 1024) {
    issues.push(`Markdown exceeds the repository-check limit: ${file}`);
    continue;
  }
  files.set(file, file.endsWith(".md") ? fs.readFileSync(file, "utf8") : "");
}
issues.push(...inspectRepository(files));
if (issues.length > 0) {
  for (const issue of issues) console.error(issue);
  process.exitCode = 1;
} else {
  console.log(`Repository checks passed for ${tracked.length} tracked files.`);
}
