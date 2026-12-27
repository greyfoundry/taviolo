import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import { satteri } from "@astrojs/markdown-satteri";
import { legacyPortable } from "./legacy-portable.mjs";
import { readFileSync } from "node:fs";
import { siteSettings } from "./site-settings.mjs";

const settings = siteSettings(process.env);
const portableNavigation = JSON.parse(readFileSync(new URL("./src/content/docs/meta.json", import.meta.url), "utf8"));
const pageRoutes = portableNavigation.pages.flatMap(entry => {
  const match = entry.match(/^\[[^\]]+\]\((\/taviolo(?:\/[^)]*)?)\)$/);
  return match ? [match[1]] : [];
});

export default defineConfig({
  site: settings.site,
  base: settings.base,
  trailingSlash: "always",
  output: "static",
  markdown: { processor: satteri({ mdastPlugins: [legacyPortable(settings.base, pageRoutes)] }) },
  integrations: [
    starlight({
      title: "Taviolo",
      description: "A local-first content platform. Scope, architecture and development documentation.",
      logo: { src: "./src/assets/mark.svg", alt: "" },
      favicon: "/favicon.svg",
      social: [{ icon: "github", label: "GitHub", href: "https://github.com/greyfoundry/taviolo" }],
      editLink: { baseUrl: "https://github.com/greyfoundry/taviolo/edit/main/docs/" },
      lastUpdated: true,
      components: { SiteTitle: "./src/components/SiteTitle.astro" },
      customCss: ["@fontsource-variable/public-sans/wght.css", "./src/styles/custom.css"],
      expressiveCode: { defaultProps: { wrap: true } },
      head: [
        { tag: "meta", attrs: { name: "robots", content: settings.production ? "index,follow" : "noindex,nofollow" } },
        { tag: "meta", attrs: { name: "source-revision", content: settings.revision } },
        { tag: "meta", attrs: { name: "documentation-stream", content: "main" } },
      ],
      sidebar: [
        {
          label: "Start here",
          items: [
            { label: "Introduction", slug: "index" },
            { label: "Vision and scope", slug: "overview" },
            { label: "Development status", slug: "status" },
          ],
        },
        {
          label: "Understand Taviolo",
          items: [
            { label: "Architecture", slug: "architecture" },
            { label: "Runtime decision", slug: "decisions/runtime-and-coordination" },
            { label: "Acquisition input storage", slug: "decisions/acquisition-input-storage" },
            { label: "Native verified content", slug: "decisions/native-verified-content" },
            { label: "Native HTTP acquisition", slug: "decisions/native-http-source" },
            { label: "Persistent source cooldowns", slug: "decisions/persistent-source-cooldowns" },
            { label: "Native partial recovery", slug: "decisions/native-partial-recovery" },
            { label: "Explicit partial cleanup", slug: "decisions/native-partial-cleanup" },
            { label: "Bounded acquisition selection", slug: "decisions/bounded-acquisition-selection" },
            { label: "Joined HTTP execution", slug: "decisions/joined-http-execution" },
            { label: "Native content commands", slug: "decisions/native-content-commands" },
            { label: "Contributing", slug: "developers/contributing" },
          ],
        },
        {
          label: "Documentation",
          items: [
            { label: "Authoring and components", slug: "documentation/authoring" },
            { label: "Deployment and rollback", slug: "documentation/deployment" },
            { label: "Versions and compatibility", slug: "documentation/versioning" },
            { label: "API reference strategy", slug: "documentation/api-references" },
          ],
        },
      ],
    }),
  ],
});
