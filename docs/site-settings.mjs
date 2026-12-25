/** Validate build metadata before it can affect canonical URLs or source links. */
export function siteSettings(env) {
  const production = env.DOCS_PRODUCTION === "true";
  if (production && !env.DOCS_SITE) throw new Error("Production builds require DOCS_SITE from the host.");
  const url = env.DOCS_SITE ? new URL(env.DOCS_SITE) : undefined;
  if (url && !["http:", "https:"].includes(url.protocol)) throw new Error("DOCS_SITE must use HTTP or HTTPS.");
  if (production && url.protocol !== "https:") throw new Error("Production DOCS_SITE must use HTTPS.");
  if (url && (url.username || url.password || url.search || url.hash)) {
    throw new Error("DOCS_SITE cannot contain credentials, a query or a fragment.");
  }
  const revision = env.DOCS_REVISION ?? "main";
  if (!/^(?:main|[a-f0-9]{40}|[a-f0-9]{64})$/.test(revision)) {
    throw new Error("Documentation revision must be main or a full commit identifier.");
  }
  return {
    site: url?.origin,
    base: url ? `${url.pathname.replace(/\/$/, "")}/` : "/",
    production,
    revision,
  };
}
