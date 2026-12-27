import assert from "node:assert/strict";
import { readFileSync, readdirSync, lstatSync } from "node:fs";
import { resolve, relative } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { parseFrontmatter } from "astro/markdown";
import { markdownToMdast, mdxToMdast } from "satteri";

const root = fileURLToPath(new URL("../../", import.meta.url));
const manifest = JSON.parse(readFileSync(resolve(root, ".greyfoundry/docs.json"), "utf8"));
const content = resolve(root, manifest.contentDirectory);
const assets = resolve(root, manifest.assetsDirectory);
function files(directory) {
  return readdirSync(directory).flatMap(name => {
    const path = resolve(directory, name);
    const info = lstatSync(path);
    assert.equal(info.isSymbolicLink(), false, "Imported source must be a regular file or directory.");
    return info.isDirectory() ? files(path) : [path];
  });
}
const pages = files(content).filter(path => /\.mdx?$/.test(path)).map(path => {
  const source = readFileSync(path, "utf8");
  const { frontmatter, content: body } = parseFrontmatter(source);
  const id = relative(content, path).replaceAll("\\", "/").replace(/\.mdx?$/, "");
  const route = "/taviolo" + (id === "index" ? "" : "/" + id);
  const tree = (path.endsWith(".mdx") ? mdxToMdast : markdownToMdast)(body, { position: false });
  return { id, route, frontmatter, source, tree };
});
const assetPaths = new Set(files(assets).map(path => "/taviolo/" + relative(assets, path).replaceAll("\\", "/")));
const pagePaths = new Set(pages.map(page => page.route));
function visit(node, callback) {
  callback(node);
  for (const child of node.children ?? []) visit(child, callback);
}

test("the source manifest names the existing content and public asset directories", () => {
  assert.equal(manifest.schemaVersion, 1);
  assert.equal(manifest.name, "Taviolo");
  assert.equal(manifest.path, "taviolo");
  assert.equal(manifest.enabled, true);
  assert.ok(pagePaths.has("/taviolo"));
  assert.ok(assetPaths.has("/taviolo/favicon.svg"));
  assert.equal(readFileSync(resolve(assets, "mark.svg"), "utf8"), readFileSync(resolve(root, "docs/src/assets/mark.svg"), "utf8"));
});

test("portable navigation is an independent root and covers every authored page once", () => {
  const meta = JSON.parse(readFileSync(resolve(content, "meta.json"), "utf8"));
  assert.equal(meta.root, true);
  assert.equal(meta.title, "Taviolo");
  const routes = [];
  for (const entry of meta.pages) {
    if (/^---.+---$/.test(entry)) continue;
    const match = entry.match(/^\[[^\]]+\]\((\/taviolo(?:\/[^)#?]+)?)\)$/);
    assert.ok(match, "Navigation must use explicit project links.");
    routes.push(match[1]);
  }
  assert.equal(new Set(routes).size, routes.length);
  assert.deepEqual(routes.toSorted(), [...pagePaths].toSorted());
  for (const directory of ["decisions", "documentation", "developers"]) {
    const child = JSON.parse(readFileSync(resolve(content, directory, "meta.json"), "utf8"));
    const actual = pages.filter(page => page.id.startsWith(directory + "/")).map(page => page.id.slice(directory.length + 1));
    assert.deepEqual(child.pages.toSorted(), actual.toSorted());
  }
});

test("portable pages retain informative metadata and have no host-specific imports or origin", () => {
  for (const page of pages) {
    assert.ok(typeof page.frontmatter.title === "string" && page.frontmatter.title.trim());
    assert.ok(typeof page.frontmatter.description === "string" && page.frontmatter.description.trim().length >= 20);
    assert.equal(page.source.includes("greyfoundry.github.io"), false);
    visit(page.tree, node => {
      assert.notEqual(node.type, "mdxjsEsm", "The shared map supplies components without page imports.");
      if (["mdxFlowExpression", "mdxTextExpression"].includes(node.type)) {
        assert.equal(node.value.includes("import.meta"), false);
      }
    });
  }
});

test("actual parsed project links and assets resolve from canonical no-slash page URLs", () => {
  for (const page of pages) {
    const check = value => {
      if (!value || value.startsWith("#") || /^[a-z][a-z0-9+.-]*:/i.test(value)) return;
      assert.match(value, /^\/taviolo(?:[/?#]|$)/);
      const target = new URL(value, "https://docs.example" + page.route);
      if (assetPaths.has(target.pathname)) return;
      assert.ok(pagePaths.has(target.pathname), "Project page links must use existing canonical paths.");
    };
    visit(page.tree, node => {
      if (["link", "image", "definition"].includes(node.type)) check(node.url);
      if (["mdxJsxFlowElement", "mdxJsxTextElement"].includes(node.type)) {
        for (const item of node.attributes) {
          if (["href", "src"].includes(item.name)) {
            assert.equal(typeof item.value, "string", "Portable destinations must not use host expressions.");
            check(item.value);
          }
        }
      }
    });
  }
});
