import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import test from "node:test";

const read = path => fs.readFileSync(new URL(`../${path}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

test("source and static documentation distribute the standard licence and Greyfoundry notice", () => {
  const licence = read("LICENSE");
  assert.equal(createHash("sha256").update(licence).digest("hex"), "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30", "keep the canonical Apache 2.0 text unmodified");
  const notice = read("NOTICE");
  assert.ok(notice.includes("A Greyfoundry project"));
  assert.ok(notice.includes("Original source: https://github.com/greyfoundry/taviolo"));
  assert.equal(read("docs/public/licenses/taviolo-Apache-2.0.txt"), licence);
  assert.equal(read("docs/public/licenses/taviolo-NOTICE.txt"), notice);
});

test("tooling and documentation package metadata declare Apache 2.0 without enabling publication", () => {
  for (const file of ["package.json", "docs/package.json"]) {
    const manifest = JSON.parse(read(file));
    assert.equal(manifest.license, "Apache-2.0", file);
    assert.equal(manifest.private, true, file);
  }
});
