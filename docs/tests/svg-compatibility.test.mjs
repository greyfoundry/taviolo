import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";

const require = createRequire(import.meta.url);
const fromAstro = createRequire(require.resolve("astro"));
const { optimize } = fromAstro("svgo");

test("Astro's SVG optimizer handles nested CSS selectors and inherited paint", () => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><style>.icon > .paint:not(.unused){fill:#123456}</style><g class="icon"><rect class="paint" x="1" y="2" width="5" height="6"/></g></svg>';
  const result = optimize(svg);
  assert.match(result.data, /<svg/);
  assert.match(result.data, /#123456/);
  assert.match(result.data, /viewBox="0 0 32 32"/);
});

test("the optimizer preserves referenced gradient definitions", () => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><defs><linearGradient id="paint"><stop stop-color="#fff"/><stop offset="1" stop-color="#000"/></linearGradient></defs><rect width="32" height="32" fill="url(#paint)"/></svg>';
  const result = optimize(svg);
  assert.match(result.data, /linearGradient/);
  assert.match(result.data, /url\(#/);
});

test("malformed SVG remains a build error rather than accepted output", () => {
  assert.throws(() => optimize("<svg><g></svg>"));
});
