import { defineCollection } from "astro:content";
import { docsLoader } from "@astrojs/starlight/loaders";
import { pageSchema } from "../content-schema.mjs";

export const collections = {
  docs: defineCollection({
    loader: docsLoader(),
    schema: pageSchema,
  }),
};
