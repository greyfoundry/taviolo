import { createQueueController, describeEntry } from "./queue-client.mjs";

const byId = (id) => document.getElementById(id);
const queue = createQueueController();
let supported = false;
let authenticated = false;
let sessionGeneration = 0;
let checking = false;

function queueButtons(state) {
  byId("refresh").disabled = !state.library || state.phase === "loading" || !authenticated || checking;
  byId("next-page").disabled = !state.nextAfter || state.phase !== "loaded" || !authenticated || checking;
  byId("start-again").disabled = !state.library || state.after === "0" || state.phase === "loading" || !authenticated || checking;
}
function sessionView(signedIn, message) {
  authenticated = signedIn;
  byId("session-message").textContent = message;
  byId("login-form").hidden = signedIn || !supported;
  byId("sign-out").hidden = !signedIn;
  byId("library-fields").disabled = !signedIn || !supported || checking;
  byId("login-fields").disabled = checking;
  byId("sign-out").disabled = checking;
  byId("check-connection").disabled = checking;
  queueButtons(queue.state);
  if (queue.state.phase === "idle") byId("placeholder-detail").textContent = signedIn
    ? "Choose a library to see its current queue." : "Sign in and choose a library to get started.";
}

queue.subscribe((state) => {
  byId("queue-message").textContent = state.message;
  byId("queue-results").setAttribute("aria-busy", String(state.phase === "loading"));
  queueButtons(state);
  byId("queue-list").replaceChildren();
  byId("queue-list").hidden = state.phase !== "loaded";
  byId("queue-placeholder").hidden = state.phase === "loaded";
  const placeholders = {
    idle: ["Your downloads, in view", "Sign in and choose a library to get started."],
    loading: ["Loading your queue", "Reading the current page from your installation."],
    empty: [state.after === "0" ? "Your queue is clear" : "No downloads on this page", "New downloads may appear later. Refresh to check again."],
    error: ["Queue could not be loaded", "Your downloads have not been changed. Use Refresh page to try again."],
  };
  if (placeholders[state.phase]) {
    byId("placeholder-title").textContent = placeholders[state.phase][0];
    byId("placeholder-detail").textContent = placeholders[state.phase][1];
  }
  for (const entry of state.entries) {
    const view = describeEntry(entry);
    const row = document.createElement("li");
    if (entry.kind === "job") row.dataset.state = entry.state.state;
    const heading = document.createElement("div"); heading.className = "record-heading";
    const title = document.createElement("h3"); title.textContent = view.title;
    const status = document.createElement("span"); status.className = "job-status"; status.textContent = view.status;
    const detail = document.createElement("p"); detail.className = "record-detail"; detail.textContent = view.detail;
    heading.append(title, status); row.append(heading, detail); byId("queue-list").append(row);
  }
  if (state.httpStatus === 401) sessionView(false, "Your session is no longer active. Sign in again.");
});

async function api(path, options = {}) {
  return fetch(path, { credentials: "same-origin", cache: "no-store", redirect: "error", signal: AbortSignal.timeout(15_000), ...options });
}
function validSession(body) {
  return body !== null && typeof body === "object" && typeof body.authenticated === "boolean"
    && (!body.authenticated || (Number.isSafeInteger(body.expires_at) && body.expires_at >= 0));
}
async function connect() {
  const generation = ++sessionGeneration;
  checking = true; queue.clear();
  sessionView(false, "Connecting to your installation…");
  try {
    const capabilities = await api("/api");
    if (!capabilities.ok) throw new Error("unavailable");
    const body = await capabilities.json();
    if (generation !== sessionGeneration) return;
    supported = body.api_major === 1 && Array.isArray(body.capabilities) && body.capabilities.includes("http-queue-read-v1");
    if (!supported) {
      sessionView(false, "This installation does not provide the API v1 queue view.");
      return;
    }
    if (body.local_password_setup_needed === true) {
      supported = false;
      sessionView(false, "A local operator needs to set up sign-in on this installation.");
      return;
    }
    const response = await api("/api/v1/session");
    if (!response.ok) throw new Error("unavailable");
    const session = await response.json();
    if (!validSession(session)) throw new Error("unavailable");
    if (generation !== sessionGeneration) return;
    sessionView(session.authenticated, session.authenticated ? "Signed in on this installation." : "Sign in to read your download queue.");
  } catch {
    if (generation === sessionGeneration) { supported = false; sessionView(false, "Cannot connect to your installation. Check the connection and try again."); }
  } finally {
    if (generation === sessionGeneration) { checking = false; sessionView(authenticated, byId("session-message").textContent); }
  }
}

byId("check-connection").addEventListener("click", connect);
byId("login-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const name = byId("login-name").value;
  const password = byId("password").value;
  byId("password").value = "";
  if (new TextEncoder().encode(name).length > 64 || new TextEncoder().encode(password).length > 1024 || !name || !password) {
    sessionView(false, "Enter a login name and password within this installation’s supported limits.");
    return;
  }
  const generation = ++sessionGeneration;
  checking = true; queue.clear(); sessionView(false, "Signing in…");
  try {
    const response = await api("/api/v1/session", { method: "POST", headers: { "content-type": "application/json", "x-taviolo-request": "1" }, body: JSON.stringify({ login_name: name, password }) });
    if (generation !== sessionGeneration) return;
    if (response.status === 401) { sessionView(false, "Sign-in was not accepted. Check your login name and password."); return; }
    if (!response.ok) throw new Error("unavailable");
    const session = await response.json();
    if (!validSession(session) || !session.authenticated) throw new Error("unavailable");
    if (generation !== sessionGeneration) return;
    sessionView(true, "Signed in on this installation.");
  } catch {
    if (generation === sessionGeneration) sessionView(false, "Sign-in could not be confirmed. Check the connection before trying again.");
  } finally {
    if (generation === sessionGeneration) {
      checking = false; sessionView(authenticated, byId("session-message").textContent);
      if (authenticated) byId("library").focus();
    }
  }
});
byId("sign-out").addEventListener("click", async () => {
  const generation = ++sessionGeneration;
  checking = true; queue.clear(); sessionView(false, "Signing out…");
  try {
    const response = await api("/api/v1/session", { method: "DELETE", headers: { "x-taviolo-request": "1" } });
    if (!response.ok) throw new Error("unavailable");
    if (generation !== sessionGeneration) return;
    sessionView(false, "Signed out of this installation.");
  } catch {
    if (generation === sessionGeneration) sessionView(false, "Sign-out could not be confirmed. Check the connection and retry sign-out if still signed in.");
  } finally {
    if (generation === sessionGeneration) { checking = false; sessionView(authenticated, byId("session-message").textContent); }
  }
});
byId("library-form").addEventListener("submit", (event) => {
  event.preventDefault();
  const input = byId("library"); input.setCustomValidity("");
  try { queue.selectLibrary(input.value); }
  catch { input.setCustomValidity("Enter a library number from 1 to 9223372036854775807."); input.reportValidity(); }
});
byId("library").addEventListener("input", () => byId("library").setCustomValidity(""));
byId("refresh").addEventListener("click", () => queue.refresh());
byId("start-again").addEventListener("click", () => queue.startAgain());
byId("next-page").addEventListener("click", () => queue.nextPage());
connect();
