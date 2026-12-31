import { createServer } from "node:http";
import { readFileSync } from "node:fs";

const types = { "index.html": "text/html; charset=utf-8", "styles.css": "text/css; charset=utf-8", "app.mjs": "text/javascript; charset=utf-8", "queue-client.mjs": "text/javascript; charset=utf-8" };
const assets = new Map(Object.entries(types).map(([name, type]) => [name, { type, body: readFileSync(new URL(`../${name}`, import.meta.url)) }]));
const server = createServer((request, response) => {
  const path = new URL(request.url, "http://127.0.0.1:4323").pathname;
  if (request.method === "GET" && path === "/favicon.ico") { response.writeHead(204); response.end(); return; }
  const name = path === "/" || path === "/queue/" ? "index.html" : path.replace(/^\/(?:queue\/)?/, "");
  const asset = assets.get(name);
  if (request.method !== "GET" || !asset) { response.writeHead(404); response.end(); return; }
  response.writeHead(200, { "content-type": asset.type, "cache-control": "no-store" }); response.end(asset.body);
});
server.listen(4323, "127.0.0.1");
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => server.close());
