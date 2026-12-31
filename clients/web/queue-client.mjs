// Presentation and bounded live reads only. Native sessions and grants own authority.
const I64_MAX = 9223372036854775807n;
const I64_MIN = -9223372036854775808n;
const U64_MAX = 18446744073709551615n;

function invalid() { throw new TypeError("Unsupported queue response"); }
function record(value) { return value !== null && typeof value === "object" && !Array.isArray(value); }
function decimal(value, minimum, maximum) {
  if (typeof value !== "string" || value.length > 20 || !/^-?(0|[1-9]\d*)$/.test(value)) invalid();
  const number = BigInt(value);
  if (number.toString() !== value || number < minimum || number > maximum) invalid();
  return value;
}
function position(value) { return decimal(value, 1n, I64_MAX); }
function counter(value) {
  if (!Number.isInteger(value) || value < 0 || value > 4294967295) invalid();
  return value;
}
function jobState(value) {
  if (!record(value) || typeof value.state !== "string") invalid();
  switch (value.state) {
    case "ready": return { state: value.state, not_before_unix_seconds: decimal(value.not_before_unix_seconds, I64_MIN, I64_MAX) };
    case "reconciling":
      if (typeof value.cancel_requested !== "boolean") invalid();
      return { state: value.state, cancel_requested: value.cancel_requested };
    case "running": case "cancelling": case "completed": case "cancelled": case "failed":
      return { state: value.state };
    default: return { state: "unknown" };
  }
}

export function decodeQueuePage(value) {
  if (!record(value) || value.api_major !== 1 || !Array.isArray(value.entries)
    || value.entries.length > 50 || !Object.hasOwn(value, "next_after")) invalid();
  const next_after = value.next_after === null ? null : position(value.next_after);
  const entries = value.entries.map((entry) => {
    if (!record(entry) || typeof entry.kind !== "string") invalid();
    if (entry.kind === "blocked") return { kind: "blocked", id: position(entry.id) };
    if (entry.kind !== "job") return { kind: "unknown" };
    return {
      kind: "job", id: position(entry.id), max_bytes: decimal(entry.max_bytes, 0n, U64_MAX),
      attempts: counter(entry.attempts), max_attempts: counter(entry.max_attempts),
      created_at_unix_seconds: decimal(entry.created_at_unix_seconds, I64_MIN, I64_MAX),
      state: jobState(entry.state),
    };
  });
  if (entries.length === 0 && next_after !== null) invalid();
  return { entries, next_after };
}

export function describeEntry(entry) {
  if (entry.kind === "blocked") return {
    title: `Record ${entry.id}`, status: "Unavailable record",
    detail: "This position is present, but its download details are unavailable.",
  };
  if (entry.kind !== "job") return {
    title: "Queue record", status: "Unknown record",
    detail: "This client cannot describe this record. It remains part of the page.",
  };
  const labels = {
    ready: "Ready", running: "Running", cancelling: "Cancelling", reconciling: "Reconciling",
    completed: "Completed", cancelled: "Cancelled", failed: "Failed", unknown: "Unknown state",
  };
  let detail = `Admission ceiling: ${entry.max_bytes} bytes. Attempts: ${entry.attempts} of ${entry.max_attempts}.`;
  if (entry.state.state === "ready") detail += ` Eligible no earlier than Unix second ${entry.state.not_before_unix_seconds}.`;
  if (entry.state.state === "completed") detail += " Offline availability for this device is not verified here.";
  return {
    title: `Download ${entry.id}`,
    status: entry.state.state === "reconciling" && entry.state.cancel_requested
      ? "Reconciling cancellation" : labels[entry.state.state],
    detail,
  };
}

function requestMessage(status) {
  switch (status) {
    case 401: return "Sign in again to read this queue.";
    case 403: return "Your current access does not permit reading this library queue.";
    case 404: return "The queue resource is not available on this installation.";
    case 429: return "The installation is busy. Wait before trying again.";
    default: return "The queue is unavailable. Try again when the installation is reachable.";
  }
}

export function createQueueController({ fetchPage = globalThis.fetch, timeoutMs = 15_000 } = {}) {
  const listeners = new Set();
  let generation = 0;
  let request;
  let state = Object.freeze({ phase: "idle", library: null, after: "0", entries: [], nextAfter: null, message: "Choose a library to view its queue.", httpStatus: null });
  function publish(next) {
    state = Object.freeze({ ...next, entries: Object.freeze(next.entries) });
    for (const listener of listeners) listener(state);
  }
  async function load(library, after) {
    const current = ++generation;
    request?.abort();
    const ownRequest = new AbortController();
    request = ownRequest;
    publish({ phase: "loading", library, after, entries: [], nextAfter: null, message: "Loading queue…", httpStatus: null });
    const timer = setTimeout(() => ownRequest.abort(), timeoutMs);
    try {
      const response = await fetchPage(`/api/v1/libraries/${library}/http-jobs?after=${after}&limit=50`, {
        credentials: "same-origin", cache: "no-store", redirect: "error", signal: ownRequest.signal,
      });
      if (current !== generation) return;
      if (!response.ok) {
        publish({ ...state, phase: "error", message: requestMessage(response.status), httpStatus: response.status });
        return;
      }
      const page = decodeQueuePage(await response.json());
      if (current !== generation) return;
      if (page.next_after !== null && BigInt(page.next_after) <= BigInt(after)) invalid();
      publish({ ...state, phase: page.entries.length ? "loaded" : "empty", entries: page.entries, nextAfter: page.next_after,
        message: page.entries.length ? `${page.entries.length} queue ${page.entries.length === 1 ? "record" : "records"} on this page.` : "No downloads on this page.", httpStatus: null });
    } catch (error) {
      if (current !== generation) return;
      publish({ ...state, phase: "error", message: error instanceof TypeError && error.message === "Unsupported queue response"
        ? "This client cannot read the queue response. Check that the installation supports API v1."
        : requestMessage(null), httpStatus: null });
    } finally {
      clearTimeout(timer);
      if (current === generation) request = undefined;
    }
  }
  return {
    get state() { return state; },
    subscribe(listener) { listeners.add(listener); listener(state); return () => listeners.delete(listener); },
    selectLibrary(library) { return load(position(library), "0"); },
    refresh() { return state.library === null ? Promise.resolve() : load(state.library, state.after); },
    nextPage() { return state.nextAfter === null || state.phase === "loading" ? Promise.resolve() : load(state.library, state.nextAfter); },
    startAgain() { return state.library === null ? Promise.resolve() : load(state.library, "0"); },
    clear() {
      ++generation; request?.abort(); request = undefined;
      publish({ phase: "idle", library: null, after: "0", entries: [], nextAfter: null, message: "Choose a library to view its queue.", httpStatus: null });
    },
  };
}
