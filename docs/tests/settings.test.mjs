import assert from "node:assert/strict";
import test from "node:test";
import { siteSettings } from "../site-settings.mjs";

test("local and PR builds are no-index and need no production URL", () => {
  assert.deepEqual(siteSettings({}), { site: undefined, base: "/", production: false, revision: "main" });
});

test("production requires an explicit secure host URL", () => {
  assert.throws(() => siteSettings({ DOCS_PRODUCTION: "true" }), /DOCS_SITE/);
  assert.throws(() => siteSettings({ DOCS_PRODUCTION: "true", DOCS_SITE: "http://example.com/docs/" }), /HTTPS/);
});

test("project hosting derives its base path from the actual host metadata", () => {
  const settings = siteSettings({
    DOCS_PRODUCTION: "true", DOCS_SITE: "https://example.com/project/",
    DOCS_REVISION: "a".repeat(40),
  });
  assert.deepEqual(settings, {
    site: "https://example.com", base: "/project/", production: true, revision: "a".repeat(40),
  });
});

test("Pages metadata with or without a trailing slash produces identical route bases", () => {
  const withSlash = siteSettings({ DOCS_SITE: "https://example.com/project/" });
  const withoutSlash = siteSettings({ DOCS_SITE: "https://example.com/project" });
  assert.deepEqual(withoutSlash, withSlash);
  const canonicalBase = `${withoutSlash.site}${withoutSlash.base}`;
  assert.equal(new URL("architecture/", canonicalBase).href, "https://example.com/project/architecture/");
});

test("host credentials and query/fragment configuration are rejected", () => {
  for (const url of ["https://user:pass@example.com/", "https://example.com/?token=x", "https://example.com/#x"]) {
    assert.throws(() => siteSettings({ DOCS_SITE: url }), /credentials|query|fragment/);
  }
});

test("source provenance is main or a real full-length commit identifier", () => {
  assert.throws(() => siteSettings({ DOCS_REVISION: "unreviewed/branch" }), /revision/);
  assert.equal(siteSettings({ DOCS_REVISION: "f".repeat(64) }).revision, "f".repeat(64));
});
