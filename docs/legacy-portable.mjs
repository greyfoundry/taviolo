/** Temporary legacy Pages rendering; authored MDX stays portable to the shared site. */
export function legacyPortable(base, pageRoutes = []) {
  const aliases = { Cards: "CardGrid", Card: "LinkCard", Callout: "Aside", Tabs: "Tabs", Tab: "TabItem" };
  const calloutTypes = { info: "note", warn: "caution", error: "danger", success: "tip", idea: "tip" };
  const pages = new Set(pageRoutes);
  const legacyUrl = value => {
    if (typeof value !== "string" || !/^\/taviolo(?:[/?#]|$)/.test(value)) return value;
    const target = new URL(value, "https://legacy.invalid");
    if (pages.has(target.pathname.replace(/\/$/, "")) && !target.pathname.endsWith("/")) target.pathname += "/";
    return base + target.pathname.slice("/taviolo".length).replace(/^\//, "") + target.search + target.hash;
  };
  const attribute = (node, name) => node.attributes.find(item => item.name === name)?.value;
  const plain = node => ["text", "paragraph", "break"].includes(node.type)
    && (node.children ?? []).every(plain);
  function element(node, ctx) {
    if (node.name === "Tab") {
      const value = attribute(node, "value");
      if (typeof value !== "string" || !value.trim()) throw new Error("Legacy Tab requires a literal value.");
      ctx.setAttribute(node, "label", value);
    }
    if (node.name === "Card") {
      if (typeof attribute(node, "href") !== "string" || !node.children.every(plain)) {
        throw new Error("Legacy Card supports linked plain-text descriptions only.");
      }
      ctx.setAttribute(node, "description", ctx.textContent(node).trim().replace(/\s+/g, " "));
      ctx.setField(node, "children", []);
    }
    if (node.name === "Callout") {
      const type = attribute(node, "type") ?? "info";
      if (!Object.hasOwn(calloutTypes, type)) throw new Error("Unsupported legacy Callout type.");
      ctx.setAttribute(node, "type", calloutTypes[type]);
    }
    for (const item of node.attributes) {
      if (["href", "src"].includes(item.name) && typeof item.value === "string") {
        const rewritten = legacyUrl(item.value);
        if (rewritten !== item.value) ctx.setAttribute(node, item.name, rewritten);
      }
    }
  }
  const link = (node, ctx) => {
    const rewritten = legacyUrl(node.url);
    if (rewritten !== node.url) ctx.setField(node, "url", rewritten);
  };
  return {
    name: "taviolo-legacy-portable-content",
    // Astro hashes serializable options; closure-only routes leave cached Markdown stale.
    options: { base, pageRoutes: [...pages].sort() },
    before(root, ctx) {
      if (ctx.sourceFormat !== "mdx") return;
      const used = new Set();
      const visit = node => {
        if (["mdxJsxFlowElement", "mdxJsxTextElement"].includes(node.type) && Object.hasOwn(aliases, node.name)) used.add(node.name);
        for (const child of node.children ?? []) visit(child);
      };
      visit(root);
      if (used.size) {
        const imports = [...used].map(name => aliases[name] === name ? name : `${aliases[name]} as ${name}`);
        ctx.prependChild(root, { type: "mdxjsEsm", value: `import { ${imports.join(", ")} } from "@astrojs/starlight/components";` });
      }
    },
    link,
    image: link,
    definition: link,
    mdxJsxFlowElement: element,
    mdxJsxTextElement: element,
  };
}
