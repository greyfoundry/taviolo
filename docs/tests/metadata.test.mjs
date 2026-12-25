import assert from "node:assert/strict";
import test from "node:test";
import { z } from "astro/zod";
import { pageSchema } from "../content-schema.mjs";

const schema = pageSchema({ image: () => z.string() });

test("the actual Starlight schema rejects missing titles and descriptions", () => {
  for (const metadata of [{}, { title: "Title" }, { description: "A sufficiently descriptive summary." }]) {
    assert.equal(schema.safeParse(metadata).success, false);
  }
});

test("the actual Starlight schema rejects empty or uninformative metadata", () => {
  assert.equal(schema.safeParse({ title: " ", description: "A sufficiently descriptive summary." }).success, false);
  assert.equal(schema.safeParse({ title: "Title", description: "too short" }).success, false);
});

test("the extended schema retains Starlight's own field validation", () => {
  const valid = { title: "Title", description: "A sufficiently descriptive summary." };
  assert.equal(schema.safeParse(valid).success, true);
  assert.equal(schema.safeParse({ ...valid, template: "invented" }).success, false);
});
