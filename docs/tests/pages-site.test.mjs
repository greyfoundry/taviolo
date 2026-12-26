import assert from "node:assert/strict";
import test from "node:test";
import { pagesSiteUrl } from "../pages-site.mjs";
import { siteSettings } from "../site-settings.mjs";

test("owned GitHub Pages HTTP metadata resolves to the HTTPS project URL", () => {
  for (const source of ["http://greyfoundry.github.io/taviolo", "http://greyfoundry.github.io/taviolo/"]) {
    assert.equal(pagesSiteUrl(source, "greyfoundry/taviolo"), "https://greyfoundry.github.io/taviolo/");
  }
  assert.equal(pagesSiteUrl("http://greyfoundry.github.io/", "greyfoundry/greyfoundry.github.io"), "https://greyfoundry.github.io/");
});

test("existing secure provider and custom-domain URLs preserve their route bases", () => {
  assert.equal(pagesSiteUrl("https://greyfoundry.github.io/taviolo/", "greyfoundry/taviolo"), "https://greyfoundry.github.io/taviolo/");
  assert.equal(pagesSiteUrl("https://docs.example.com/guide", "greyfoundry/taviolo"), "https://docs.example.com/guide/");
});

test("HTTP custom domains, other owners, projects, ports and lookalikes fail closed", () => {
  for (const source of [
    "http://docs.example.com/taviolo/", "http://other.github.io/taviolo/",
    "http://greyfoundry.github.io/other/", "http://greyfoundry.github.io/",
    "http://greyfoundry.github.io.evil.example/taviolo/", "http://github.io/taviolo/",
    "http://greyfoundry.github.io:8080/taviolo/", "https://docs.example.com:8443/",
  ]) assert.throws(() => pagesSiteUrl(source, "greyfoundry/taviolo"));
});

test("malformed or secret-bearing hosting metadata and repository IDs are rejected safely", () => {
  for (const source of [undefined, "", "/taviolo/", "file:///taviolo/", "javascript:alert(1)",
    "https://sensitive-user:sensitive-value@example.com/", "https://example.com/?sensitive=x", "https://example.com/#sensitive",
    " https://greyfoundry.github.io/taviolo/", "https://greyfoundry.github.io/taviolo/\n", "http:\\greyfoundry.github.io\\taviolo\\",
  ]) {
    assert.throws(() => pagesSiteUrl(source, "greyfoundry/taviolo"), error => !error.message.includes("sensitive"));
  }
  for (const repository of [undefined, "", "greyfoundry", "greyfoundry/taviolo/extra", "../taviolo", "greyfoundry/..", "greyfoundry/a b"])
    assert.throws(() => pagesSiteUrl("http://greyfoundry.github.io/taviolo/", repository));
});

test("production validation still rejects raw HTTP and accepts only the resolved secure URL", () => {
  const raw = "http://greyfoundry.github.io/taviolo";
  assert.throws(() => siteSettings({ DOCS_PRODUCTION: "true", DOCS_SITE: raw }), /HTTPS/);
  const resolved = pagesSiteUrl(raw, "greyfoundry/taviolo");
  const settings = siteSettings({ DOCS_PRODUCTION: "true", DOCS_SITE: resolved, DOCS_REVISION: "a".repeat(40) });
  assert.equal(settings.site, "https://greyfoundry.github.io");
  assert.equal(settings.base, "/taviolo/");
  assert.equal(settings.production, true);
});
