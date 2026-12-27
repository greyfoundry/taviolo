import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { globSync } from "node:fs";
import { siteSettings } from "../site-settings.mjs";

const settings = siteSettings(process.env);
const canonicalBase = settings.site ? `${settings.site}${settings.base}` : undefined;

const routes = [
  "", "overview/", "status/", "architecture/", "developers/contributing/",
  "decisions/runtime-and-coordination/",
  "decisions/acquisition-input-storage/",
  "decisions/native-verified-content/",
  "decisions/native-http-source/",
  "decisions/native-partial-recovery/",
  "decisions/native-partial-cleanup/",
  "decisions/bounded-acquisition-selection/",
  "decisions/joined-http-execution/",
  "decisions/native-content-commands/",
  "documentation/authoring/", "documentation/deployment/",
  "documentation/versioning/", "documentation/api-references/",
];

test("generated text artifacts contain no private paths or credential patterns", async ({ request, baseURL }) => {
  const files = [...globSync("**/*", { cwd: new URL("../dist/", import.meta.url) })];
  expect(files.length).toBeGreaterThan(10);
  for (const file of files) {
    const relative = file.replaceAll("\\", "/");
    expect(relative).not.toMatch(/(?:^|\/)[.](?:local|private)(?:\/|$)/);
    if (!/\.(?:html|js|mjs|css|json|xml|txt)$/.test(file)) continue;
    const response = await request.get(new URL(relative, baseURL).href);
    expect(response.ok(), relative).toBe(true);
    const text = await response.text();
    expect(text, relative).not.toMatch(/(?:[A-Z]:[\\/]+Users[\\/]|[/]Users[/]|[.](?:local|private)[\\/])/i);
    expect(text, relative).not.toMatch(/(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----)/);
  }
});

test("all public pages, same-origin links, assets, anchors and metadata work", async ({ page, request, baseURL }) => {
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  const links = new Set<string>();
  const resources = new Set<string>();
  const ids = new Map<string, string[]>();
  for (const route of routes) {
    const response = await page.goto(new URL(route, baseURL).href);
    expect(response?.status(), route).toBe(200);
    await expect(page.locator("h1")).toHaveCount(1);
    expect((await page.title()).length).toBeGreaterThan(5);
    expect((await page.locator('meta[name="description"]').getAttribute("content"))?.length).toBeGreaterThanOrEqual(20);
    await expect(page.getByRole("link", { name: "Documentation version: main, development" })).toBeVisible();
    const expectedRobots = process.env.DOCS_PRODUCTION === "true" ? "index,follow" : "noindex,nofollow";
    await expect(page.locator('meta[name="robots"]')).toHaveAttribute("content", expectedRobots);
    await expect(page.locator('meta[name="source-revision"]')).toHaveAttribute("content", process.env.DOCS_REVISION ?? "main");
    await expect(page.locator('meta[name="documentation-stream"]')).toHaveAttribute("content", "main");
    if (canonicalBase) {
      await expect(page.locator('link[rel="canonical"]')).toHaveAttribute("href", new URL(route, canonicalBase).href);
    }
    ids.set(new URL(page.url()).pathname, await page.locator("[id]").evaluateAll(elements => elements.map(element => element.id)));
    for (const href of await page.locator("a[href]").evaluateAll(elements => elements.map(element => (element as HTMLAnchorElement).href))) {
      if (new URL(href).origin === new URL(baseURL!).origin) links.add(href);
    }
    for (const url of await page.locator("script[src], img[src], link[rel=stylesheet], link[rel=icon]").evaluateAll(elements =>
      elements.map(element => (element as HTMLImageElement).src || (element as HTMLLinkElement).href))) {
      resources.add(url);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  }
  for (const href of [...links, ...resources]) {
    const url = new URL(href);
    expect(url.pathname.startsWith(new URL(baseURL!).pathname), href).toBe(true);
    expect(url.pathname, href).not.toMatch(/\/\.(?:local|private)\//);
    const response = await request.get(url.href);
    expect(response.ok(), href).toBe(true);
    if (url.hash && ids.has(url.pathname)) {
      expect(ids.get(url.pathname), href).toContain(decodeURIComponent(url.hash.slice(1)));
    }
  }
  expect(errors).toEqual([]);
});

test("search works without external network access and handles empty results", async ({ page, baseURL }) => {
  const externalRequests: string[] = [];
  await page.route("**/*", route => {
    if (new URL(route.request().url()).origin !== new URL(baseURL!).origin) {
      externalRequests.push(route.request().url());
      return route.abort();
    }
    return route.continue();
  });
  await page.goto(baseURL!);
  await page.getByRole("button", { name: "Search", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const input = dialog.getByRole("textbox", { name: "Search", exact: true });
  await input.fill("custody");
  await expect(dialog.getByRole("link", { name: /Architecture/ }).first()).toBeVisible();
  await input.fill("qzxnonexistentdocumentationterm");
  await expect(dialog.getByText(/No results/i)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).not.toBeVisible();
  expect(externalRequests).toEqual([]);
});

test("theme preference, mobile navigation and keyboard entry work", async ({ page, isMobile, baseURL }) => {
  await page.goto(baseURL!);
  await page.keyboard.press("Tab");
  await expect(page.getByRole("link", { name: /Skip to content/i })).toBeFocused();
  if (isMobile) await page.getByRole("button", { name: "Menu", exact: true }).click();
  const select = page.getByRole("combobox", { name: /Select theme/i });
  await select.selectOption("dark");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  if (isMobile) await page.getByRole("button", { name: "Menu", exact: true }).click();
  await page.getByRole("link", { name: "Architecture", exact: true }).first().click();
  await expect(page.locator("h1")).toHaveText("Architecture");
});

test("built-in tabs and copyable examples work", async ({ page, context, baseURL }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto(new URL("documentation/authoring/", baseURL).href);
  await page.getByRole("tab", { name: "Inside docs", exact: true }).click();
  await expect(page.getByRole("tabpanel", { name: "Inside docs" })).toContainText("pnpm build");
  await page.getByRole("button", { name: /Copy to clipboard/i }).first().click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toContain("title: A meaningful page title");
});

for (const theme of ["light", "dark"]) {
  test(`key pages pass automated accessibility checks in ${theme} mode`, async ({ page, baseURL }) => {
    await page.addInitScript(value => localStorage.setItem("starlight-theme", value), theme);
    for (const route of ["", "architecture/", "documentation/authoring/"]) {
      await page.goto(new URL(route, baseURL).href);
      await page.evaluate(() => document.fonts.ready);
      const result = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
      expect(result.violations, `${theme}: ${route}`).toEqual([]);
    }
  });
}
