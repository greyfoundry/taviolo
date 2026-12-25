import { z } from "astro/zod";
import { docsSchema } from "@astrojs/starlight/schema";

export const pageSchema = docsSchema({
  extend: z.object({
    title: z.string().trim().min(1),
    description: z.string().trim().min(20),
  }),
});
