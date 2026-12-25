import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";
import { pathToFileURL } from "node:url";

const require = createRequire(import.meta.url);
const fromCli = createRequire(require.resolve("markdownlint-cli2"));
const fromLint = createRequire(fromCli.resolve("markdownlint"));
const fromMath = createRequire(fromLint.resolve("micromark-extension-math"));
const { lint } = await import(pathToFileURL(fromCli.resolve("markdownlint/promise")).href);
const { micromark } = await import(pathToFileURL(fromLint.resolve("micromark")).href);
const { math, mathHtml } = await import(pathToFileURL(fromLint.resolve("micromark-extension-math")).href);
const katex = fromMath("katex");

test("the math renderer resolves outside the known vulnerable version range", () => {
  const [major, minor, patch] = katex.version.split(".").map(Number);
  assert.ok(major > 0 || minor > 18 || (minor === 18 && patch >= 2),
    `KaTeX ${katex.version} is below the patched 0.18.2 baseline`);
});

test("markdownlint still accepts math and detects malformed Markdown", async () => {
  const result = await lint({
    strings: {
      good: "# Math\n\nInline $x_1$.\n\n$$\nE = mc^2\n$$\n",
      bad: "#Broken\n",
    },
    config: { default: false, MD018: true },
  });
  assert.deepEqual(result.good, []);
  assert.deepEqual(result.bad.map((issue) => issue.ruleNames[0]), ["MD018"]);
});

test("the math extension renders inline and display equations", () => {
  const html = micromark("$x_1$\n\n$$\nE = mc^2\n$$\n", {
    extensions: [math()],
    htmlExtensions: [mathHtml()],
  });
  assert.match(html, /class="math math-inline"/);
  assert.match(html, /class="math math-display"/);
  assert.match(html, /class="katex"/);
  assert.match(html, /class="katex-display"/);
});

test("the math extension preserves strict and tolerant invalid-input handling", () => {
  const render = (throwOnError) => micromark("$\\frac{1$\n", {
    extensions: [math()],
    htmlExtensions: [mathHtml({ throwOnError })],
  });
  assert.throws(() => render(true), { name: "ParseError" });
  assert.match(render(false), /class="katex-error"/);
});
