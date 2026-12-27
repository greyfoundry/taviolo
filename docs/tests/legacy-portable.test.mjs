import assert from "node:assert/strict";
import test from "node:test";
import { markdownToHtml, mdxToJs } from "satteri";
import { legacyPortable } from "../legacy-portable.mjs";
import { satteri } from "@astrojs/markdown-satteri";

test("portable tabs compile to working legacy labels without changing fenced examples", () => {
  const source = '<Tabs items={["Root", "Inside"]}>\n<Tab value="Root">First</Tab>\n<Tab value="Inside">Second</Tab>\n</Tabs>\n\n```mdx\n<Tab value="Untouched">Example</Tab>\n```';
  const { code } = mdxToJs(source, { mdastPlugins: [legacyPortable("/")] });
  assert.ok(code.includes("TabItem as Tab"));
  assert.match(code, /label:\s*"Root"/);
  assert.match(code, /label:\s*"Inside"/);
  assert.ok(code.includes('value=\\"Untouched\\"'));
});

test("portable cards and callouts preserve their body through actual compilation", () => {
  const source = '<Cards>\n<Card title="Architecture" href="/taviolo/architecture">\nOwnership and recovery.\n</Card>\n</Cards>\n\n<Callout type="idea" title="Guidance">Keep the reader in control.</Callout>';
  const { code } = mdxToJs(source, { mdastPlugins: [legacyPortable("/")] });
  assert.ok(code.includes("LinkCard as Card"));
  assert.ok(code.includes("Aside as Callout"));
  assert.match(code, /description:\s*"Ownership and recovery\."/);
  assert.match(code, /href:\s*"\/architecture"/);
  assert.match(code, /type:\s*"tip"/);
  assert.ok(code.includes("Keep the reader in control."));
});

test("only project link destinations are rebased, including definitions and assets", () => {
  const source = '[Guide](/taviolo/documentation/authoring#metadata)\n\n![Mark](/taviolo/mark.svg)\n\n[Home][root]\n\n[root]: /taviolo#intro\n\n[Other](/taviolo-other/guide)\n\n[External](https://example.test/taviolo/guide)\n\n```txt\n/taviolo/untouched\n```';
  for (const base of ["/", "/taviolo/", "/preview/"]) {
    const { html } = markdownToHtml(source, { mdastPlugins: [legacyPortable(base)] });
    assert.ok(html.includes(`href="${base}documentation/authoring#metadata"`));
    assert.ok(html.includes(`src="${base}mark.svg"`));
    assert.ok(html.includes(`href="${base}#intro"`));
    assert.ok(html.includes('href="/taviolo-other/guide"'));
    assert.ok(html.includes('href="https://example.test/taviolo/guide"'));
    assert.ok(html.includes("/taviolo/untouched"));
  }
});

test("unsupported legacy component shapes fail rather than discard content", () => {
  for (const source of ['<Tab>Missing label</Tab>', '<Callout type="invented">Body</Callout>', '<Card href="/taviolo"><img src="/taviolo/mark.svg" /></Card>']) {
    assert.throws(() => mdxToJs(source, { mdastPlugins: [legacyPortable("/")] }));
  }
});

test("only known page routes regain legacy slashes while assets, queries and anchors survive", () => {
  const source = '[Page](/taviolo/architecture?mode=read#scope)\n\n[Root](/taviolo#intro)\n\n![Mark](/taviolo/mark.svg)\n\n[Unknown](/taviolo/unknown)';
  for (const base of ["/", "/taviolo/"]) {
    const { html } = markdownToHtml(source, { mdastPlugins: [legacyPortable(base, ["/taviolo", "/taviolo/architecture"])] });
    assert.ok(html.includes(`href="${base}architecture/?mode=read#scope"`));
    assert.ok(html.includes(`href="${base}#intro"`));
    assert.ok(html.includes(`src="${base}mark.svg"`));
    assert.ok(html.includes(`href="${base}unknown"`));
  }
});

// Astro serializes processor options to decide whether rendered Markdown is stale.
test("legacy compiler cache identity changes with known routes and hosting base", () => {
  const processor = (base, routes) => satteri({ mdastPlugins: [legacyPortable(base, routes)] });
  const initial = processor("/", []);
  const routed = processor("/", ["/taviolo/status"]);
  const project = processor("/taviolo/", ["/taviolo/status"]);
  assert.notEqual(JSON.stringify(initial), JSON.stringify(routed), "A newly known route must invalidate cached Markdown.");
  assert.notEqual(JSON.stringify(routed), JSON.stringify(project), "A changed hosting base must invalidate cached Markdown.");
  const source = "[Status](/taviolo/status)";
  assert.match(markdownToHtml(source, initial.options).html, /href="\/status"/);
  assert.match(markdownToHtml(source, routed.options).html, /href="\/status\/"/);
  assert.match(markdownToHtml(source, project.options).html, /href="\/taviolo\/status\/"/);
});
