import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { createHash } from "node:crypto";

const job = (id = "1", state = { state: "running" }) => ({ kind: "job", id, max_bytes: "18446744073709551615", attempts: 1, max_attempts: 3, created_at_unix_seconds: "0", state });
const pageBody = (entries = [], next_after = null) => ({ api_major: 1, entries, next_after });
const runtimeErrors = new WeakMap();
test.beforeEach(async ({ page }) => {
  const errors = { runtime: [], console: [] };
  runtimeErrors.set(page, errors);
  page.on("pageerror", (error) => errors.runtime.push(error.message));
  page.on("console", (message) => {
    if (["error", "warning"].includes(message.type())) errors.console.push(message.text());
  });
});
test.afterEach(async ({ page, browser }, info) => {
  const errors = runtimeErrors.get(page);
  expect(errors.runtime).toEqual([]);
  expect(errors.console.filter(message => !/^Failed to load resource: the server responded with a status of (401|403|503)\b/.test(message))).toEqual([]);
  if (info.status === "passed") {
    await page.evaluate(() => window.scrollTo(0, 0));
    const screenshot = await page.screenshot({ path: info.outputPath("queue-view.png"), fullPage: true });
    await info.attach("queue-view", { body: screenshot, contentType: "image/png" });
    console.log(JSON.stringify({ test: info.title, project: info.project.name, browserVersion: browser.version(), viewport: page.viewportSize(), runtimeErrors: errors.runtime, expectedFixtureHTTPMessages: errors.console, screenshotSHA256: createHash("sha256").update(screenshot).digest("hex") }));
  }
});
async function installation(page, { signedIn = true, queue = () => pageBody(), capabilities } = {}) {
  const requests = [];
  await page.route("**/api{,/**}", async (route) => {
    const request = route.request(); const url = new URL(request.url());
    if (url.pathname === "/api") {
      await route.fulfill({ json: capabilities ?? { api_major: 1, capabilities: ["browser-session-v1", "http-queue-read-v1"] } }); return;
    }
    if (url.pathname === "/api/v1/session") {
      if (request.method() === "POST") {
        expect(request.postDataJSON()).toEqual({ login_name: "fixture-owner", password: "owned-synthetic-password" });
        expect(request.headers()["x-taviolo-request"]).toBe("1"); signedIn = true;
      }
      if (request.method() === "DELETE") {
        expect(request.headers()["x-taviolo-request"]).toBe("1"); signedIn = false;
        await route.fulfill({ status: 204 }); return;
      }
      await route.fulfill({ json: signedIn ? { authenticated: true, expires_at: 1800000000 } : { authenticated: false } }); return;
    }
    requests.push(url.pathname + url.search);
    await queue(route, url, requests);
  });
  return requests;
}
async function openQueue(page, library = "1") {
  await page.getByLabel("Library number", { exact: true }).fill(library);
  await page.getByRole("button", { name: "Open queue", exact: true }).click();
}
async function healthy(page) {
  await expect(page).toHaveTitle("Download queue · Taviolo");
  await expect(page.getByRole("heading", { name: "Download queue", exact: true })).toBeVisible();
  const result = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
  expect(result.violations).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
}

test("normal sign-in clears the password, focuses library choice and sign-out clears the queue", async ({ page }) => {
  await installation(page, { signedIn: false, queue: (route) => route.fulfill({ json: pageBody([job()]) }) });
  await page.goto("/");
  await page.getByLabel("Login name", { exact: true }).fill("fixture-owner");
  await page.getByLabel("Password", { exact: true }).fill("owned-synthetic-password");
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page.getByLabel("Password", { exact: true })).toHaveValue("");
  await expect(page.getByLabel("Library number", { exact: true })).toBeFocused();
  await openQueue(page);
  await expect(page.getByRole("heading", { name: "Download 1", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: "Signed out" })).toBeVisible();
  await expect(page.getByRole("list", { name: "Download records" })).toBeHidden();
  expect(await page.evaluate(() => [Object.keys(localStorage), Object.keys(sessionStorage)])).toEqual([[], []]);
  await healthy(page);
});

test("loading is announced before a successful empty page", async ({ page }) => {
  let finish;
  await installation(page, { queue: (route) => new Promise((resolve) => {
    finish = async () => { await route.fulfill({ json: pageBody() }); resolve(); };
  }) });
  await page.goto("/"); await openQueue(page);
  await expect(page.getByRole("status").filter({ hasText: "Loading queue" })).toBeVisible();
  await expect(page.locator("#queue-results")).toHaveAttribute("aria-busy", "true");
  await expect(page.getByRole("heading", { name: "Your queue is clear" })).toHaveCount(0);
  await expect.poll(() => typeof finish).toBe("function"); await finish();
  await expect(page.getByRole("heading", { name: "Your queue is clear" })).toBeVisible();
  await expect(page.locator("#queue-results")).toHaveAttribute("aria-busy", "false");
  await healthy(page);
});

test("live paging preserves large positions and displays blocked and future records", async ({ page }) => {
  const requests = await installation(page, { queue: (route, url) => route.fulfill({ json: url.searchParams.get("after") === "0"
    ? pageBody([job("9007199254740993", { state: "failed" }), { kind: "blocked", id: "9007199254740994" }, { kind: "future_kind" }], "9007199254740995")
    : pageBody([job("9007199254740996", { state: "completed" })]) }) });
  await page.goto("/"); await openQueue(page, "9223372036854775807");
  await expect(page.getByRole("heading", { name: "Download 9007199254740993", exact: true })).toBeVisible();
  await expect(page.getByText("Unavailable record", { exact: true })).toBeVisible();
  await expect(page.getByText("Unknown record", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Next page" }).click();
  await expect(page.getByText("Completed", { exact: true })).toBeVisible();
  await expect(page.getByText(/Offline availability for this device is not verified here/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Next page" })).toBeDisabled();
  expect(requests[1]).toBe("/api/v1/libraries/9223372036854775807/http-jobs?after=9007199254740995&limit=50");
  await healthy(page);
});

test("failed downloads and unavailable reads remain distinct and refresh retries", async ({ page }) => {
  let count = 0;
  await installation(page, { queue: (route) => ++count === 2
    ? route.fulfill({ status: 503, json: { title: "fixture private detail" } })
    : route.fulfill({ json: pageBody([job("1", { state: "failed" })]) }) });
  await page.goto("/"); await openQueue(page);
  await expect(page.getByText("Failed", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Refresh page" }).click();
  await expect(page.getByRole("heading", { name: "Queue could not be loaded" })).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: "queue is unavailable" })).toBeVisible();
  await expect(page.getByText("fixture private detail")).toHaveCount(0);
  await healthy(page);
  await page.getByRole("button", { name: "Refresh page" }).click();
  await expect(page.getByText("Failed", { exact: true })).toBeVisible();
});

test("an expired normal session clears visible metadata and offers sign-in", async ({ page }) => {
  let count = 0;
  await installation(page, { queue: (route) => ++count === 1
    ? route.fulfill({ json: pageBody([job()]) }) : route.fulfill({ status: 401, json: {} }) });
  await page.goto("/"); await openQueue(page);
  await expect(page.getByRole("heading", { name: "Download 1", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Refresh page" }).click();
  await expect(page.getByRole("status").filter({ hasText: "session is no longer active" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
  await expect(page.getByRole("list", { name: "Download records" })).toBeHidden();
  await healthy(page);
});

test("current grant denial is a request state and never an empty queue", async ({ page }) => {
  await installation(page, { queue: (route) => route.fulfill({ status: 403, json: {} }) });
  await page.goto("/"); await openQueue(page);
  await expect(page.getByRole("status").filter({ hasText: "current access" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Your queue is clear" })).toHaveCount(0);
  await healthy(page);
});

test("unsupported installations provide a clear connection message", async ({ page }) => {
  await installation(page, { capabilities: { api_major: 2, capabilities: ["http-queue-read-v1"] } });
  await page.goto("/");
  await expect(page.getByRole("status").filter({ hasText: "does not provide" })).toBeVisible();
  await expect(page.getByLabel("Library number", { exact: true })).toBeDisabled();
  await healthy(page);
});

test("the static client works at a nested asset base and refresh is keyboard operable", async ({ page }) => {
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const requests = await installation(page, { queue: (route) => route.fulfill({ json: pageBody() }) });
  await page.goto("/queue/");
  await page.getByLabel("Library number", { exact: true }).fill("1");
  await page.getByRole("button", { name: "Open queue", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Your queue is clear" })).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Refresh page" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect.poll(() => requests.length).toBe(2);
  await healthy(page);
  expect(errors).toEqual([]);
});
