import assert from "node:assert/strict";
import test from "node:test";
import { decodeQueuePage, describeEntry, createQueueController } from "../clients/web/queue-client.mjs";

const job = (id = "1", state = { state: "running" }) => ({
  kind: "job", id, max_bytes: "18446744073709551615", attempts: 1, max_attempts: 3,
  created_at_unix_seconds: "-1", state,
});
const page = (entries = [], next_after = null) => ({ api_major: 1, entries, next_after });
const response = (body, status = 200) => new Response(JSON.stringify(body), { status });
const deferred = () => {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
};

test("queue client retains exact decimal positions and admission ceilings", () => {
  const decoded = decodeQueuePage(page([job("9007199254740993")], "9007199254740993"));
  assert.equal(decoded.entries[0].id, "9007199254740993");
  assert.equal(decoded.entries[0].max_bytes, "18446744073709551615");
  assert.equal(decoded.entries[0].created_at_unix_seconds, "-1");
  assert.equal(decoded.next_after, "9007199254740993");
});

test("queue client presents existing lifecycle states without progress or pause claims", () => {
  const states = [
    [{ state: "ready", not_before_unix_seconds: "10" }, "Ready"],
    [{ state: "running" }, "Running"],
    [{ state: "cancelling" }, "Cancelling"],
    [{ state: "reconciling", cancel_requested: true }, "Reconciling cancellation"],
    [{ state: "reconciling", cancel_requested: false }, "Reconciling"],
    [{ state: "completed" }, "Completed"],
    [{ state: "cancelled" }, "Cancelled"],
    [{ state: "failed" }, "Failed"],
  ];
  for (const [state, label] of states) {
    const decoded = decodeQueuePage(page([job("1", state)]));
    const view = describeEntry(decoded.entries[0]);
    assert.equal(view.status, label);
    assert.equal(view.title, "Download 1");
    assert.ok(!view.detail.includes("%"));
    assert.ok(!view.status.includes("Paused"));
    if (label === "Completed") assert.match(view.detail, /offline availability.*not verified/i);
  }
});

test("blocked and additive unknown records retain their positions without invented metadata", () => {
  const decoded = decodeQueuePage(page([
    { kind: "blocked", id: "2" }, { kind: "future_kind" },
    job("4", { state: "future_state" }),
  ]));
  assert.equal(decoded.entries.length, 3);
  assert.equal(describeEntry(decoded.entries[0]).status, "Unavailable record");
  assert.equal(describeEntry(decoded.entries[1]).status, "Unknown record");
  assert.equal(describeEntry(decoded.entries[2]).status, "Unknown state");
});

test("queue response requires its explicit continuation, supported major and represented fields", () => {
  for (const input of [
    { api_major: 1, entries: [] }, page([], 1), { ...page(), api_major: 2 },
    page([{ ...job(), max_bytes: 1 }]), page([{ ...job(), attempts: "1" }]),
    page([job("1", { state: "ready" })]),
    page([job("1", { state: "reconciling" })]),
    page(Array.from({ length: 51 }, () => job())),
  ]) assert.throws(() => decodeQueuePage(input), /queue response/i);
  assert.equal(decodeQueuePage({ ...page(), future_field: true }).entries.length, 0);
});

test("queue request has an observable loading state and only then successful empty state", async () => {
  const wait = deferred();
  const controller = createQueueController({ fetchPage: () => wait.promise });
  const states = [];
  controller.subscribe((state) => states.push(state.phase));
  const pending = controller.selectLibrary("1");
  assert.equal(controller.state.phase, "loading");
  wait.resolve(response(page()));
  await pending;
  assert.deepEqual(states, ["idle", "loading", "empty"]);
});

test("queue reads use fixed same-origin routes, credentials and exact string cursors", async () => {
  const requests = [];
  const controller = createQueueController({ fetchPage: async (url, options) => {
    requests.push({ url, options });
    return response(requests.length === 1 ? page([job("9007199254740993")], "9007199254740993") : page());
  } });
  await controller.selectLibrary("9223372036854775807");
  await controller.nextPage();
  assert.equal(requests[0].url, "/api/v1/libraries/9223372036854775807/http-jobs?after=0&limit=50");
  assert.equal(requests[1].url, "/api/v1/libraries/9223372036854775807/http-jobs?after=9007199254740993&limit=50");
  for (const { options } of requests) {
    assert.equal(options.credentials, "same-origin");
    assert.equal(options.cache, "no-store");
    assert.equal(options.redirect, "error");
    assert.equal(options.signal.aborted, false);
  }
  assert.equal(controller.state.phase, "empty");
  assert.equal(controller.state.nextAfter, null);
});

test("a failed download is separate from a failed queue request", async () => {
  let unavailable = false;
  const controller = createQueueController({ fetchPage: async () => unavailable
    ? response({ title: "internal detail must not be displayed" }, 503)
    : response(page([job("1", { state: "failed" })])) });
  await controller.selectLibrary("1");
  assert.equal(controller.state.phase, "loaded");
  assert.equal(describeEntry(controller.state.entries[0]).status, "Failed");
  unavailable = true;
  await controller.refresh();
  assert.equal(controller.state.phase, "error");
  assert.deepEqual(controller.state.entries, []);
  assert.match(controller.state.message, /unavailable/i);
  assert.ok(!controller.state.message.includes("internal detail"));
});

test("current session, grant and admission failures have distinct truthful messages", async () => {
  for (const [status, pattern] of [[401, /sign in/i], [403, /access/i], [429, /busy/i], [404, /not available/i]]) {
    const controller = createQueueController({ fetchPage: async () => response({}, status) });
    await controller.selectLibrary("1");
    assert.equal(controller.state.phase, "error");
    assert.equal(controller.state.httpStatus, status);
    assert.deepEqual(controller.state.entries, []);
    assert.match(controller.state.message, pattern);
  }
});

test("switching libraries ignores a previous late response and resets live paging", async () => {
  const old = deferred();
  let oldSignal;
  const controller = createQueueController({ fetchPage: (url, options) => {
    if (url.includes("/1/")) { oldSignal = options.signal; return old.promise; }
    return Promise.resolve(response(page([job("2")])));
  } });
  const first = controller.selectLibrary("1");
  await controller.selectLibrary("2");
  old.resolve(response(page([job("1")], "1")));
  await first;
  assert.equal(oldSignal.aborted, true);
  assert.equal(controller.state.library, "2");
  assert.equal(controller.state.after, "0");
  assert.equal(controller.state.entries[0].id, "2");
  assert.equal(controller.state.nextAfter, null);
});

test("clearing a view during a pending read cannot repopulate its metadata", async () => {
  const wait = deferred();
  const controller = createQueueController({ fetchPage: () => wait.promise });
  const pending = controller.selectLibrary("1");
  controller.clear();
  wait.resolve(response(page([job()])));
  await pending;
  assert.equal(controller.state.phase, "idle");
  assert.equal(controller.state.library, null);
  assert.deepEqual(controller.state.entries, []);
});

test("retry preserves the current page while start again observes a fresh first page", async () => {
  const urls = [];
  const controller = createQueueController({ fetchPage: async (url) => {
    urls.push(url);
    if (urls.length === 1) return response(page([job("5")], "5"));
    if (urls.length === 2) return response({}, 503);
    return response(page());
  } });
  await controller.selectLibrary("1"); await controller.nextPage(); await controller.refresh();
  assert.equal(urls[1], urls[2]);
  await controller.startAgain();
  assert.equal(urls[0], urls[3]);
});

test("normal unavailable transport and unsupported page observations never appear empty", async () => {
  for (const fetchPage of [async () => { throw new Error("offline"); }, async () => response({ api_major: 2 })]) {
    const controller = createQueueController({ fetchPage });
    await controller.selectLibrary("1");
    assert.equal(controller.state.phase, "error");
    assert.equal(controller.state.nextAfter, null);
  }
});

test("a pending queue read leaves loading at its normal deadline", async (context) => {
  context.mock.timers.enable({ apis: ["setTimeout"] });
  const queue = createQueueController({ fetchPage: (_url, { signal }) => new Promise((_resolve, reject) => {
    signal.addEventListener("abort", () => reject(new Error("owned read stopped")), { once: true });
  }) });
  const pending = queue.selectLibrary("1");
  assert.equal(queue.state.phase, "loading");
  context.mock.timers.tick(15_000);
  await pending;
  assert.equal(queue.state.phase, "error");
  assert.deepEqual(queue.state.entries, []);
  assert.equal(queue.state.nextAfter, null);
  assert.match(queue.state.message, /unavailable/i);
});
