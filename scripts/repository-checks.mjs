import path from "node:path";

function privatePath(file) {
  const parts = file.split("/");
  const name = parts.at(-1);
  return parts.some((part) => [".local", ".private", "node_modules", "target"].includes(part))
    || name === ".env"
    || (name.startsWith(".env.") && !/\.example$/.test(name))
    || name === ".dev.vars"
    || name.startsWith(".dev.vars.")
    || /\.(?:key|pem)$/.test(name);
}

function proseOnly(text) {
  let fence;
  const lines = [];
  for (const line of text.split(/\r?\n/)) {
    const marker = line.match(/^\s*(`{3,}|~{3,})/);
    if (marker) {
      if (!fence) fence = marker[1];
      else if (marker[1][0] === fence[0] && marker[1].length >= fence.length) fence = undefined;
    } else if (!fence) lines.push(line);
  }
  return lines.join("\n");
}

export function inspectRepository(files) {
  const issues = [];
  const readmes = new Set(["README.md"]);
  for (const [file, text] of files) {
    if (file === ".github/README.md") {
      issues.push("Metadata README shadows the root repository overview; use .github/automation.md");
    }
    if (privatePath(file)) {
      issues.push(`Private path is tracked: ${file}`);
      continue;
    }
    let directory = path.posix.dirname(file);
    while (directory !== ".") {
      if (directory !== ".github" && !directory.startsWith("docs/")) readmes.add(`${directory}/README.md`);
      directory = path.posix.dirname(directory);
    }
    // Website routes and anchors are checked against the built site, not source paths.
    if (!file.endsWith(".md") || file.startsWith("docs/src/content/docs/")) continue;
    const prose = proseOnly(text);
    const links = [
      ...[...prose.matchAll(/!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g)].map((match) => match[1]),
      ...[...prose.matchAll(/^\s{0,3}\[[^\]]+\]:\s+(\S+)/gm)].map((match) => match[1]),
    ];
    for (const href of links) {
      if (/^(?:https?:|mailto:|#)/i.test(href)) continue;
      let target;
      try {
        target = decodeURIComponent(href.split("#")[0]);
      } catch {
        issues.push(`Invalid link encoding in ${file}`);
        continue;
      }
      const resolved = path.posix.normalize(path.posix.join(path.posix.dirname(file), target));
      if (resolved.startsWith("../") || path.posix.isAbsolute(target) || privatePath(resolved)) {
        issues.push(`Private or escaping link in ${file}: ${href}`);
      } else if (!files.has(resolved) && !files.has(path.posix.join(resolved, "README.md"))) {
        issues.push(`Broken link in ${file}: ${href}`);
      }
    }
  }
  for (const readme of readmes) {
    if (!files.has(readme)) issues.push(`Missing ownership README: ${readme}`);
  }
  return issues;
}
