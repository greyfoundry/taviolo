/** Resolve trusted Pages metadata without allowing an insecure production URL. */
export function pagesSiteUrl(raw, repository) {
  const invalid = () => new Error("Invalid Pages hosting metadata.");
  const parts = typeof repository === "string" ? repository.split("/") : [];
  if (parts.length !== 2
    || !/^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/.test(parts[0])
    || !/^[A-Za-z0-9_.-]{1,100}$/.test(parts[1])
    || [".", ".."].includes(parts[1])
    || typeof raw !== "string" || !raw
    || [...raw].some(character => character === "\\" || character.charCodeAt(0) <= 32 || character.charCodeAt(0) === 127)) {
    throw invalid();
  }
  let url;
  try {
    url = new URL(raw);
  } catch {
    throw invalid();
  }
  if (!["http:", "https:"].includes(url.protocol)
    || url.username || url.password || url.search || url.hash || url.port) throw invalid();
  const owner = parts[0].toLowerCase();
  const repositoryPath = parts[1].toLowerCase() === `${owner}.github.io` ? "/" : `/${parts[1]}/`;
  const routeBase = `${url.pathname.replace(/\/+$/, "")}/`;
  if (url.protocol === "http:") {
    if (url.hostname !== `${owner}.github.io` || routeBase !== repositoryPath) throw invalid();
    url.protocol = "https:";
  }
  url.pathname = routeBase;
  return url.href;
}
