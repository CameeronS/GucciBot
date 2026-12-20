#!/usr/bin/env node
// Verification harness for GucciBot's real Preact UI (rust/app/ui) in headless Chromium via CDP.
// Zero external npm dependencies (uses Node 22+ built-in WebSocket, fetch, http, child_process).

import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync, appendFileSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(HERE, "../../../..");
const UI_DIR = join(REPO_ROOT, "rust/app/ui");
const DEFAULT_SEED = join(REPO_ROOT, "rust/app/look/two-bots.json");
const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
};

function findBrowser() {
  return [
    process.env.CHROME,
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  ].find((p) => p && existsSync(p));
}

function currentGitSha() {
  try {
    return execFileSync("git", ["rev-parse", "--short", "HEAD"], { cwd: REPO_ROOT, encoding: "utf8" }).trim();
  } catch {
    return "unknown";
  }
}

function runDirFor(runId) {
  return `/tmp/guccibot-verify-${runId}`;
}

function evidenceDirFor(runId) {
  return join(REPO_ROOT, "build", "verify-guccibot", runId);
}

function parseArgs(argv) {
  const cmd = argv[0];
  const flags = {};
  const rest = [];
  for (let i = 1; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith("--")) {
      const key = a.slice(2);
      const next = argv[i + 1];
      if (!next || next.startsWith("--")) {
        flags[key] = true;
      } else {
        flags[key] = next;
        i++;
      }
    } else {
      rest.push(a);
    }
  }
  return { cmd, flags, rest };
}

function pidAlive(pid) {
  if (!pid || typeof pid !== "number") return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function loadSession(runId) {
  const dir = runDirFor(runId);
  const path = join(dir, "session.json");
  if (!existsSync(path)) {
    throw new Error(`No active session for run-id "${runId}" (${path} not found). Run launch first.`);
  }
  return JSON.parse(readFileSync(path, "utf8"));
}

// ---------- Daemon mode: serves rust/app/ui + stateful Tauri IPC bridge + manages Chromium ----------

function createInitialState(seedPath, runnerOverride) {
  const view = JSON.parse(readFileSync(seedPath, "utf8"));
  if (runnerOverride && view.agents) {
    view.agents.runner = runnerOverride;
    if (runnerOverride !== "t3Code") {
      view.agents.found = runnerOverride === "claude" ? "Claude Code 2.1.352"
        : runnerOverride === "codex" ? "Codex 0.179.0"
        : "Antigravity ACP";
    }
  }
  return {
    view,
    nextLineId: (view.lines?.reduce((m, l) => Math.max(m, l.id || 0), 0) ?? 0) + 1,
    nextRuleId: 100,
    nextRoundId: 100,
    nextGrantId: 100,
    // Per-bot transcripts so switching bots shows each bot's own chat.
    linesByBot: Object.fromEntries(
      view.bots.map((b) => [b.id, b.id === view.current ? [...(view.lines ?? [])] : []])
    ),
    draftsByBot: Object.fromEntries(view.bots.map((b) => [b.id, ""])),
    secrets: {}, // name -> stored (never returned to UI, only names)
    grantsByBot: {}, // botId -> [{ id, name, url, auth }]
    elevenlabs: { enabled: false, hasKey: false, voiceId: "" },
    errors: [],
  };
}

function applyAct(state, act) {
  const v = state.view;
  const bot = (id) => v.bots.find((b) => b.id === (id ?? v.current));
  switch (act.do) {
    case "switchTo": {
      if (bot(act.id)) {
        state.linesByBot[v.current] = [...v.lines];
        state.draftsByBot[v.current] = v.draft.text;
        v.current = act.id;
        v.lines = [...(state.linesByBot[act.id] ?? [])];
        v.draft.text = state.draftsByBot[act.id] ?? "";
        v.draft.revision = (v.draft.revision ?? 0) + 1;
      }
      break;
    }
    case "type": {
      const target = act.bot ?? v.current;
      state.draftsByBot[target] = act.text ?? "";
      if (target === v.current) v.draft.text = act.text ?? "";
      break;
    }
    case "submit": {
      const target = act.bot ?? v.current;
      const text = (state.draftsByBot[target] ?? v.draft.text ?? "").trim();
      if (!text) break;
      const currentBot = bot(target);
      const userLine = {
        createdAt: new Date().toISOString(),
        id: state.nextLineId++,
        kind: { type: "user" },
        text,
        images: [],
        imageCount: 0,
      };
      const replyLine = {
        createdAt: new Date().toISOString(),
        id: state.nextLineId++,
        kind: { type: "reply" },
        text: `${currentBot?.name ?? "Bot"} received: ${text}`,
        images: [],
        imageCount: 0,
      };
      const list = state.linesByBot[target] ?? [];
      list.push(userLine, replyLine);
      state.linesByBot[target] = list;
      state.draftsByBot[target] = "";
      if (target === v.current) {
        v.lines = [...list];
        v.draft.text = "";
        v.draft.revision = (v.draft.revision ?? 0) + 1;
      }
      break;
    }
    case "addRule": {
      const b = bot(act.id);
      if (b && act.text?.trim()) {
        b.rules.push({
          id: String(state.nextRuleId++),
          text: act.text.trim(),
          isOn: true,
          addedBy: { type: "user" },
          addedAt: Date.now(),
          kind: "remember",
        });
      }
      break;
    }
    case "switchRule": {
      const b = bot(act.id);
      const r = b?.rules.find((x) => x.id === act.rule);
      if (r) r.isOn = !!act.isOn;
      break;
    }
    case "removeRule": {
      const b = bot(act.id);
      if (b) b.rules = b.rules.filter((x) => x.id !== act.rule);
      break;
    }
    case "copyRules": {
      const src = bot(act.id);
      if (src) {
        const picked = src.rules.filter((r) => (act.rules ?? []).includes(r.id));
        for (const toId of act.to ?? []) {
          const dst = bot(toId);
          if (!dst) continue;
          for (const r of picked) {
            if (!dst.rules.some((x) => x.text.trim() === r.text.trim() && x.kind === r.kind)) {
              dst.rules.push({ ...r, id: String(state.nextRuleId++) });
            }
          }
        }
      }
      break;
    }
    case "saveRound": {
      const b = bot(act.id);
      if (b) {
        b.rounds ??= [];
        const runner = v.agents?.runner === "claude" ? "Claude Code"
          : v.agents?.runner === "codex" ? "Codex"
          : v.agents?.runner === "antigravity" ? "Antigravity" : null;
        if (act.round) {
          const existing = b.rounds.find((r) => r.id === act.round);
          if (existing) {
            Object.assign(existing, {
              name: act.name,
              source: act.source,
              threads: act.threads ?? "none",
              minutes: act.minutes,
              vault: act.vault ?? null,
              runner: act.source?.task ? runner : null,
            });
          }
        } else {
          b.rounds.push({
            id: String(state.nextRoundId++),
            name: act.name,
            source: act.source,
            threads: act.threads ?? "none",
            minutes: act.minutes,
            paused: false,
            next: Date.now() + act.minutes * 60_000,
            last: null,
            failures: 0,
            result: null,
            vault: act.vault ?? null,
            runner: act.source?.task ? runner : null,
          });
        }
      }
      break;
    }
    case "switchRound": {
      const b = bot(act.id);
      const r = b?.rounds?.find((x) => x.id === act.round);
      if (r) r.paused = !!act.paused;
      break;
    }
    case "removeRound": {
      const b = bot(act.id);
      if (b && b.rounds) b.rounds = b.rounds.filter((x) => x.id !== act.round);
      break;
    }
    case "runRound": {
      const b = bot(act.id);
      const r = b?.rounds?.find((x) => x.id === act.round);
      if (r) {
        r.last = Date.now();
        r.result = `Ran "${r.name}" successfully.`;
      }
      break;
    }
    case "runWith": {
      if (v.agents) {
        v.agents.runner = act.runner;
        v.agents.found = act.runner === "t3Code" ? null
          : act.runner === "claude" ? "Claude Code 2.1.352"
          : act.runner === "codex" ? "Codex 0.179.0"
          : "Antigravity ACP";
      }
      break;
    }
    case "chooseComputer": {
      if (v.agents) v.agents.computer = act.computer;
      break;
    }
    case "choosePause": v.pause = act.pause; break;
    case "chooseSpeed": v.speed = act.speed; break;
    case "chooseAlerts": v.alerts = act.alerts; break;
    case "chooseTheme": v.theme = act.theme; break;
    case "keepReady": v.keepsReady = !!act.on; break;
    case "speakUp": v.speaksUp = !!act.on; break;
    case "dismissProblem": v.problem = null; break;
    case "setTag": {
      const b = bot(act.id);
      if (b) b.tag = act.tag?.trim() || null;
      break;
    }
    default:
      break;
  }
}

function buildBridgeScript(initialOpen) {
  return `
    window.initialPanel = ${JSON.stringify(initialOpen ?? null)};
    (() => {
      const listeners = new Map();
      const emit = (name, payload) => {
        for (const fn of listeners.get(name) ?? []) {
          try { fn({ event: name, payload }); } catch (e) { console.error(e); }
        }
      };
      const es = new EventSource("/__events");
      es.onmessage = (e) => {
        const msg = JSON.parse(e.data);
        emit(msg.event, msg.payload);
      };
      window.__TAURI__ = {
        core: {
          invoke: async (command, args = {}) => {
            const res = await fetch("/__invoke", {
              method: "POST",
              headers: { "content-type": "application/json" },
              body: JSON.stringify({ command, args }),
            });
            const body = await res.json();
            if (!res.ok) throw body.error ?? "Invoke failed";
            return body.result;
          },
          convertFileSrc: (path, scheme) => "/__asset/" + encodeURIComponent(path),
        },
        event: {
          listen: async (name, handler) => {
            if (!listeners.has(name)) listeners.set(name, new Set());
            listeners.get(name).add(handler);
            return () => listeners.get(name)?.delete(handler);
          },
        },
        app: {
          getVersion: async () => "0.9.2-verify",
        },
        window: {
          getCurrentWindow: () => ({
            listen: async (name, handler) => {
              if (!listeners.has(name)) listeners.set(name, new Set());
              listeners.get(name).add(handler);
              return () => listeners.get(name)?.delete(handler);
            },
            isMaximized: async () => false,
            startDragging: async () => {},
            minimize: async () => {},
            toggleMaximize: async () => {},
            close: async () => {},
          }),
        },
      };
    })();
  `;
}

async function runDaemon(flags) {
  const runId = flags["run-id"];
  const seedPath = resolve(flags.seed || DEFAULT_SEED);
  const width = Number(flags.width || 900);
  const height = Number(flags.height || 700);
  const initialOpen = flags.open || null;
  const runnerOverride = flags.runner || null;
  const runDir = runDirFor(runId);
  const profileDir = join(runDir, "chrome-profile");
  const statePath = join(runDir, "state.json");
  const actionsPath = join(runDir, "actions.ndjson");
  const sessionPath = join(runDir, "session.json");
  const gitSha = currentGitSha();

  mkdirSync(profileDir, { recursive: true });
  const state = createInitialState(seedPath, runnerOverride);
  const persist = () => writeFileSync(statePath, JSON.stringify(state, null, 2));
  const recordAction = (entry) => appendFileSync(actionsPath, JSON.stringify({ ts: new Date().toISOString(), ...entry }) + "\n");
  persist();

  const sseClients = new Set();
  const broadcast = (event, payload) => {
    const chunk = `data: ${JSON.stringify({ event, payload })}\n\n`;
    for (const res of sseClients) res.write(chunk);
  };

  const server = createServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname === "/health") {
      res.setHeader("content-type", "application/json");
      return res.end(JSON.stringify({ ok: true, runId, gitSha, runDir, errors: state.errors.length }));
    }
    if (url.pathname === "/__events") {
      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
        connection: "keep-alive",
      });
      res.write(": ok\n\n");
      sseClients.add(res);
      req.on("close", () => sseClients.delete(res));
      return;
    }
    if (url.pathname === "/__invoke" && req.method === "POST") {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", () => {
        try {
          const { command, args } = JSON.parse(raw || "{}");
          recordAction({ command, args });
          let result = null;
          switch (command) {
            case "view":
              result = state.view;
              break;
            case "act":
              applyAct(state, args.act);
              persist();
              broadcast("view", state.view);
              break;
            case "elevenlabs_settings":
              result = state.elevenlabs;
              break;
            case "update_state":
              result = { stage: "idle", version: null, percent: null, error: null };
              break;
            case "vault_names":
              result = Object.keys(state.secrets).sort();
              break;
            case "save_secret": {
              const name = String(args.name || "").trim();
              if (!/^[A-Z][A-Z0-9_]{0,63}$/.test(name)) {
                res.writeHead(400, { "content-type": "application/json" });
                return res.end(JSON.stringify({ error: "Invalid secret name." }));
              }
              state.secrets[name] = { savedAt: new Date().toISOString() };
              // Replacing a secret revokes its destinations.
              for (const id of Object.keys(state.grantsByBot)) {
                state.grantsByBot[id] = state.grantsByBot[id].filter((g) => g.name !== name);
              }
              persist();
              result = Object.keys(state.secrets).sort();
              break;
            }
            case "forget_secret": {
              delete state.secrets[args.name];
              for (const id of Object.keys(state.grantsByBot)) {
                state.grantsByBot[id] = state.grantsByBot[id].filter((g) => g.name !== args.name);
              }
              persist();
              result = Object.keys(state.secrets).sort();
              break;
            }
            case "vault_grants":
              result = state.grantsByBot[args.bot] ?? [];
              break;
            case "grant_destination": {
              const list = (state.grantsByBot[args.bot] ??= []);
              list.push({
                id: String(state.nextGrantId++),
                name: args.name,
                url: args.url,
                auth: args.auth,
              });
              persist();
              result = list;
              break;
            }
            case "revoke_destination": {
              const list = (state.grantsByBot[args.bot] ??= []).filter((g) => g.id !== args.id);
              state.grantsByBot[args.bot] = list;
              persist();
              result = list;
              break;
            }
            case "round_skills":
              result = [];
              break;
            case "skill_connections":
              result = { private: [], owned: [], enabled: [] };
              break;
            case "notion_status":
              result = "off";
              break;
            case "usage":
              result = [];
              break;
            case "report":
              state.errors.push(String(args.what || "unknown error"));
              persist();
              break;
            default:
              result = null;
          }
          res.writeHead(200, { "content-type": "application/json" });
          res.end(JSON.stringify({ result }));
        } catch (err) {
          res.writeHead(500, { "content-type": "application/json" });
          res.end(JSON.stringify({ error: String(err) }));
        }
      });
      return;
    }
    if (url.pathname === "/" || url.pathname === "/main.html") {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      return res.end(`<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>GucciBot</title>
<link rel="stylesheet" href="/style.css">
<script>${buildBridgeScript(initialOpen)}</script>
<script type="module" src="/main.js"></script>
<body></body>
</html>`);
    }
    const file = join(UI_DIR, url.pathname);
    if (!file.startsWith(UI_DIR) || !existsSync(file)) {
      res.writeHead(404);
      return res.end("Not found");
    }
    res.writeHead(200, { "content-type": MIME[extname(file)] ?? "application/octet-stream" });
    res.end(readFileSync(file));
  });

  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  const httpPort = server.address().port;
  const appUrl = `http://127.0.0.1:${httpPort}/main.html`;

  const browser = findBrowser();
  if (!browser) {
    console.error("No Chromium/Chrome/Edge binary found. Set CHROME=/path/to/browser.");
    process.exit(1);
  }

  const chrome = spawn(
    browser,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-first-run",
      "--no-sandbox",
      "--remote-debugging-port=0",
      "--remote-debugging-address=127.0.0.1",
      `--user-data-dir=${profileDir}`,
      `--window-size=${width},${height}`,
      appUrl,
    ],
    { stdio: ["ignore", "pipe", "pipe"] }
  );

  // Discover the ephemeral DevTools port from DevToolsActivePort file or stderr.
  const portFile = join(profileDir, "DevToolsActivePort");
  let cdpPort = null;
  let stderrBuf = "";
  chrome.stderr.on("data", (chunk) => {
    stderrBuf += chunk.toString();
    const m = /DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)\//.exec(stderrBuf);
    if (m) cdpPort = Number(m[1]);
  });

  const deadline = Date.now() + 15000;
  while (!cdpPort && Date.now() < deadline) {
    if (existsSync(portFile)) {
      const firstLine = readFileSync(portFile, "utf8").split(/\r?\n/)[0].trim();
      if (/^\d+$/.test(firstLine)) cdpPort = Number(firstLine);
    }
    if (!cdpPort) await new Promise((r) => setTimeout(r, 100));
  }
  if (!cdpPort) {
    chrome.kill("SIGKILL");
    console.error("Chromium failed to expose CDP port.\n" + stderrBuf);
    process.exit(1);
  }

  const session = {
    runId,
    gitSha,
    httpPort,
    cdpPort,
    url: appUrl,
    serverPid: process.pid,
    chromePid: chrome.pid,
    runDir,
    evidenceDir: evidenceDirFor(runId),
    seedPath,
    width,
    height,
    startedAt: new Date().toISOString(),
  };
  writeFileSync(sessionPath, JSON.stringify(session, null, 2));

  const shutdown = () => {
    try { chrome.kill("SIGTERM"); } catch {}
    try { server.close(); } catch {}
    process.exit(0);
  };
  process.on("SIGTERM", shutdown);
  process.on("SIGINT", shutdown);
  chrome.on("exit", () => {
    try { server.close(); } catch {}
    process.exit(0);
  });
}

// ---------- CDP helper ----------

async function withCdp(session, fn) {
  const res = await fetch(`http://127.0.0.1:${session.cdpPort}/json/list`);
  const targets = await res.json();
  const page = targets.find((t) => t.type === "page" && t.url.startsWith(`http://127.0.0.1:${session.httpPort}`))
    ?? targets.find((t) => t.type === "page");
  if (!page?.webSocketDebuggerUrl) {
    throw new Error(`No CDP page target found on port ${session.cdpPort}`);
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok, fail) => {
    ws.addEventListener("open", ok, { once: true });
    ws.addEventListener("error", (e) => fail(new Error(`CDP WebSocket error: ${e.message ?? e}`)), { once: true });
  });
  let seq = 1;
  const pending = new Map();
  ws.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const { ok, fail } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) fail(new Error(`CDP ${msg.error.message}`));
      else ok(msg.result);
    }
  });
  const send = (method, params = {}) =>
    new Promise((ok, fail) => {
      const id = seq++;
      pending.set(id, { ok, fail });
      ws.send(JSON.stringify({ id, method, params }));
    });
  try {
    return await fn(send, page);
  } finally {
    ws.close();
  }
}

async function evalJs(send, expression) {
  const { result, exceptionDetails } = await send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (exceptionDetails) {
    throw new Error(exceptionDetails.exception?.description || exceptionDetails.text || "JS evaluation failed");
  }
  return result?.value;
}

function buildLocatorExpr(flags) {
  if (flags.selector) {
    return `(() => {
      const el = document.querySelector(${JSON.stringify(flags.selector)});
      if (!el) throw new Error("No element matching selector: " + ${JSON.stringify(flags.selector)});
      return el;
    })()`;
  }
  if (flags.role) {
    return `(() => {
      const wantRole = ${JSON.stringify(flags.role)}.toLowerCase();
      const wantName = ${JSON.stringify(flags.name ?? null)};
      const implicitRole = (el) => {
        const explicit = el.getAttribute("role");
        if (explicit) return explicit.toLowerCase();
        const tag = el.tagName.toLowerCase();
        if (tag === "button") return "button";
        if (tag === "a" && el.hasAttribute("href")) return "link";
        if (tag === "textarea") return "textbox";
        if (tag === "select") return "combobox";
        if (tag === "input") {
          const t = (el.type || "text").toLowerCase();
          if (t === "checkbox") return "checkbox";
          if (t === "radio") return "radio";
          if (t === "button" || t === "submit") return "button";
          return "textbox";
        }
        if (/^h[1-6]$/.test(tag)) return "heading";
        if (tag === "section" && el.getAttribute("aria-label")) return "region";
        return "";
      };
      const accessibleName = (el) => {
        const aria = el.getAttribute("aria-label");
        if (aria) return aria.trim();
        if (el.tagName === "INPUT" && el.closest("label")) {
          return el.closest("label").innerText.trim();
        }
        const id = el.id;
        if (id) {
          const lbl = document.querySelector('label[for="' + CSS.escape(id) + '"]');
          if (lbl) return lbl.innerText.trim();
        }
        return (el.innerText || el.textContent || el.getAttribute("title") || "").replace(/\\s+/g, " ").trim();
      };
      const visible = (el) => {
        if (el.closest("[hidden], [inert]")) return false;
        const style = getComputedStyle(el);
        if (style.display === "none" || style.visibility === "hidden") return false;
        const r = el.getBoundingClientRect();
        return r.width > 0 || r.height > 0 || el.tagName === "INPUT";
      };
      const all = [...document.querySelectorAll("*")].filter((el) => visible(el) && implicitRole(el) === wantRole);
      const match = wantName == null
        ? all[0]
        : all.find((el) => accessibleName(el) === wantName) || all.find((el) => accessibleName(el).includes(wantName));
      if (!match) {
        const seen = all.slice(0, 15).map((el) => accessibleName(el));
        throw new Error("No visible element with role=" + wantRole + " name=" + JSON.stringify(wantName) + ". Seen: " + JSON.stringify(seen));
      }
      return match;
    })()`;
  }
  throw new Error("Provide either --role <role> [--name <name>] or --selector <css>.");
}

// ---------- CLI Commands ----------

async function cmdLaunch(flags) {
  const runId = flags["run-id"] || `r${Date.now().toString(36)}`;
  const runDir = runDirFor(runId);
  const sessionPath = join(runDir, "session.json");
  if (existsSync(sessionPath)) {
    const existing = JSON.parse(readFileSync(sessionPath, "utf8"));
    if (pidAlive(existing.serverPid)) {
      throw new Error(`Session "${runId}" is already running (PID ${existing.serverPid}). Use another --run-id or run cleanup.`);
    }
    rmSync(runDir, { recursive: true, force: true });
  }
  mkdirSync(runDir, { recursive: true });

  const daemonArgs = [fileURLToPath(import.meta.url), "__daemon", "--run-id", runId];
  for (const k of ["seed", "width", "height", "open", "runner"]) {
    if (flags[k]) daemonArgs.push(`--${k}`, String(flags[k]));
  }
  const child = spawn(process.execPath, daemonArgs, {
    detached: true,
    stdio: "ignore",
  });
  child.unref();

  const deadline = Date.now() + 20000;
  while (!existsSync(sessionPath) && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 100));
  }
  if (!existsSync(sessionPath)) {
    throw new Error(`Timed out waiting for GucciBot verification daemon to write ${sessionPath}`);
  }
  const session = JSON.parse(readFileSync(sessionPath, "utf8"));

  // Wait until the real Preact app has fetched `view` and rendered `.window`.
  let ready = false;
  while (!ready && Date.now() < deadline) {
    try {
      ready = await withCdp(session, (send) =>
        evalJs(send, `!!document.querySelector(".window") && !!document.querySelector("header")`)
      );
    } catch {
      ready = false;
    }
    if (!ready) await new Promise((r) => setTimeout(r, 150));
  }
  if (!ready) {
    throw new Error("GucciBot UI did not reach ready state (.window + header) before timeout.");
  }

  console.log(JSON.stringify({
    status: "ready",
    runId: session.runId,
    url: session.url,
    cdpPort: session.cdpPort,
    serverPid: session.serverPid,
    chromePid: session.chromePid,
    runDir: session.runDir,
    evidenceDir: session.evidenceDir,
    gitSha: session.gitSha,
  }, null, 2));
}

async function cmdDoctor(flags) {
  const runId = flags["run-id"];
  if (!runId) throw new Error("--run-id is required");
  const session = loadSession(runId);
  const checks = {
    serverAlive: pidAlive(session.serverPid),
    chromeAlive: pidAlive(session.chromePid),
    gitShaMatch: false,
    httpHealthy: false,
    cdpOriginMatch: false,
    noUiErrors: false,
  };
  if (!checks.serverAlive || !checks.chromeAlive) {
    console.log(JSON.stringify({ ok: false, runId, checks }, null, 2));
    process.exit(1);
  }
  const health = await (await fetch(`http://127.0.0.1:${session.httpPort}/health`)).json();
  checks.httpHealthy = health.ok === true && health.runId === runId;
  checks.gitShaMatch = health.gitSha === currentGitSha();
  checks.noUiErrors = health.errors === 0;

  const pageUrl = await withCdp(session, async (send, page) => {
    const title = await evalJs(send, `document.title`);
    return { url: page.url, title };
  });
  checks.cdpOriginMatch = pageUrl.url.startsWith(`http://127.0.0.1:${session.httpPort}/`);

  const ok = Object.values(checks).every(Boolean);
  console.log(JSON.stringify({
    ok,
    runId,
    url: session.url,
    gitSha: health.gitSha,
    runDir: session.runDir,
    evidenceDir: session.evidenceDir,
    checks,
  }, null, 2));
  if (!ok) process.exit(1);
}

async function cmdClick(flags) {
  const session = loadSession(flags["run-id"]);
  const locator = buildLocatorExpr(flags);
  const info = await withCdp(session, async (send) => {
    const out = await evalJs(send, `(async () => {
      const el = ${locator};
      el.scrollIntoView({ block: "center" });
      el.click();
      await new Promise((r) => setTimeout(r, 150));
      return { tag: el.tagName.toLowerCase(), text: (el.innerText || el.getAttribute("aria-label") || "").trim().slice(0, 80) };
    })()`);
    return out;
  });
  console.log(JSON.stringify({ ok: true, action: "click", ...info }));
}

async function cmdFill(flags) {
  const session = loadSession(flags["run-id"]);
  const value = String(flags.value ?? "");
  const locator = buildLocatorExpr(flags);
  const info = await withCdp(session, async (send) => {
    return evalJs(send, `(async () => {
      const el = ${locator};
      el.scrollIntoView({ block: "center" });
      el.focus();
      const proto = el.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
      if (setter) setter.call(el, ${JSON.stringify(value)});
      else el.value = ${JSON.stringify(value)};
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
      await new Promise((r) => setTimeout(r, 120));
      return { tag: el.tagName.toLowerCase(), length: el.value.length };
    })()`);
  });
  console.log(JSON.stringify({ ok: true, action: "fill", ...info }));
}

async function cmdSelect(flags) {
  const session = loadSession(flags["run-id"]);
  const value = String(flags.value ?? "");
  const locator = buildLocatorExpr(flags);
  const info = await withCdp(session, async (send) => {
    return evalJs(send, `(async () => {
      const el = ${locator};
      const opt = [...el.options].find((o) => o.value === ${JSON.stringify(value)} || o.textContent.trim() === ${JSON.stringify(value)});
      if (!opt) throw new Error("Option not found: " + ${JSON.stringify(value)});
      el.value = opt.value;
      el.dispatchEvent(new Event("change", { bubbles: true }));
      await new Promise((r) => setTimeout(r, 150));
      return { value: el.value, label: opt.textContent.trim() };
    })()`);
  });
  console.log(JSON.stringify({ ok: true, action: "select", ...info }));
}

async function cmdPress(flags) {
  const session = loadSession(flags["run-id"]);
  const key = String(flags.key || "");
  if (!key) throw new Error("--key is required (e.g. Enter, Escape, Control+,)");
  const parts = key.split("+");
  const mainKey = parts.pop();
  let modifiers = 0;
  for (const mod of parts) {
    if (/^(alt|option)$/i.test(mod)) modifiers |= 1;
    if (/^(ctrl|control)$/i.test(mod)) modifiers |= 2;
    if (/^(meta|cmd|command)$/i.test(mod)) modifiers |= 4;
    if (/^shift$/i.test(mod)) modifiers |= 8;
  }
  const keyDefs = {
    Enter: { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 },
    Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 },
    Tab: { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 },
    ",": { key: ",", code: "Comma", windowsVirtualKeyCode: 188 },
  };
  const def = keyDefs[mainKey] ?? { key: mainKey, code: mainKey.length === 1 ? `Key${mainKey.toUpperCase()}` : mainKey };
  await withCdp(session, async (send) => {
    await send("Input.dispatchKeyEvent", { type: "keyDown", modifiers, ...def });
    await send("Input.dispatchKeyEvent", { type: "keyUp", modifiers, ...def });
    await new Promise((r) => setTimeout(r, 150));
  });
  console.log(JSON.stringify({ ok: true, action: "press", key }));
}

async function cmdResize(flags) {
  const session = loadSession(flags["run-id"]);
  const width = Number(flags.width);
  const height = Number(flags.height);
  if (!width || !height) throw new Error("--width and --height are required");
  await withCdp(session, async (send, page) => {
    const { windowId } = await send("Browser.getWindowForTarget", { targetId: page.id });
    await send("Browser.setWindowBounds", { windowId, bounds: { width, height } });
    await new Promise((r) => setTimeout(r, 150));
  });
  console.log(JSON.stringify({ ok: true, action: "resize", width, height }));
}

async function cmdAria(flags) {
  const session = loadSession(flags["run-id"]);
  const text = await withCdp(session, async (send) => {
    const { nodes } = await send("Accessibility.getFullAXTree");
    const byId = new Map(nodes.map((n) => [n.nodeId, n]));
    const lines = [];
    const walk = (id, depth) => {
      const n = byId.get(id);
      if (!n) return;
      const role = n.role?.value || "";
      const name = n.name?.value || "";
      const skip = n.ignored || role === "none" || role === "generic" || role === "InlineTextBox";
      if (!skip) {
        const props = (n.properties ?? [])
          .filter((p) => ["checked", "selected", "expanded", "disabled", "focused", "level"].includes(p.name))
          .map((p) => `${p.name}=${p.value?.value}`)
          .join(" ");
        lines.push(`${"  ".repeat(depth)}${role}${name ? ` ${JSON.stringify(name)}` : ""}${props ? ` [${props}]` : ""}`);
      }
      for (const childId of n.childIds ?? []) {
        walk(childId, skip ? depth : depth + 1);
      }
    };
    if (nodes.length) walk(nodes[0].nodeId, 0);
    return lines.join("\n") + "\n";
  });
  if (flags.out) {
    const outPath = resolve(flags.out);
    mkdirSync(dirname(outPath), { recursive: true });
    writeFileSync(outPath, text);
    console.log(JSON.stringify({ ok: true, action: "aria", out: outPath, bytes: Buffer.byteLength(text) }));
  } else {
    process.stdout.write(text);
  }
}

async function cmdScreenshot(flags) {
  const session = loadSession(flags["run-id"]);
  if (!flags.out) throw new Error("--out <path> is required");
  const outPath = resolve(flags.out);
  const { data } = await withCdp(session, (send) => send("Page.captureScreenshot", { format: "png" }));
  mkdirSync(dirname(outPath), { recursive: true });
  const buf = Buffer.from(data, "base64");
  writeFileSync(outPath, buf);
  console.log(JSON.stringify({ ok: true, action: "screenshot", out: outPath, bytes: buf.length }));
}

function cmdState(flags) {
  const session = loadSession(flags["run-id"]);
  const statePath = join(session.runDir, "state.json");
  const actionsPath = join(session.runDir, "actions.ndjson");
  const state = JSON.parse(readFileSync(statePath, "utf8"));
  const actions = existsSync(actionsPath)
    ? readFileSync(actionsPath, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l))
    : [];
  const summary = {
    runId: session.runId,
    currentBot: state.view.bots.find((b) => b.id === state.view.current)?.name,
    runner: state.view.agents?.runner,
    messageCount: state.view.lines?.length ?? 0,
    lastMessages: (state.view.lines ?? []).slice(-4).map((l) => ({ kind: l.kind.type, text: l.text })),
    rulesByBot: Object.fromEntries(state.view.bots.map((b) => [b.name, b.rules.map((r) => ({ text: r.text, isOn: r.isOn, kind: r.kind }))])),
    roundsByBot: Object.fromEntries(state.view.bots.map((b) => [b.name, (b.rounds ?? []).map((r) => ({ name: r.name, paused: r.paused, minutes: r.minutes }))])),
    secretNames: Object.keys(state.secrets).sort(),
    grantsByBot: state.grantsByBot,
    errors: state.errors,
    actionCount: actions.length,
    recentActions: actions.slice(-10),
  };
  if (flags.out) {
    const outPath = resolve(flags.out);
    mkdirSync(dirname(outPath), { recursive: true });
    writeFileSync(outPath, JSON.stringify(summary, null, 2) + "\n");
    console.log(JSON.stringify({ ok: true, action: "state", out: outPath }));
  } else {
    console.log(JSON.stringify(summary, null, 2));
  }
}

function cmdCleanup(flags) {
  const runId = flags["run-id"];
  if (!runId) throw new Error("--run-id is required");
  const runDir = runDirFor(runId);
  const sessionPath = join(runDir, "session.json");
  const killed = [];
  if (existsSync(sessionPath)) {
    const session = JSON.parse(readFileSync(sessionPath, "utf8"));
    for (const [label, pid] of [["chrome", session.chromePid], ["server", session.serverPid]]) {
      if (pidAlive(pid)) {
        try {
          process.kill(pid, "SIGTERM");
          killed.push({ label, pid });
        } catch {}
      }
    }
  }
  if (existsSync(runDir)) {
    rmSync(runDir, { recursive: true, force: true });
  }
  console.log(JSON.stringify({
    ok: true,
    action: "cleanup",
    runId,
    killed,
    removedRunDir: runDir,
    preservedEvidenceDir: evidenceDirFor(runId),
  }, null, 2));
}

// ---------- Dispatch ----------

const { cmd, flags } = parseArgs(process.argv.slice(2));
try {
  switch (cmd) {
    case "__daemon": await runDaemon(flags); break;
    case "launch": await cmdLaunch(flags); break;
    case "doctor": await cmdDoctor(flags); break;
    case "click": await cmdClick(flags); break;
    case "fill": await cmdFill(flags); break;
    case "select": await cmdSelect(flags); break;
    case "press": await cmdPress(flags); break;
    case "resize": await cmdResize(flags); break;
    case "aria": await cmdAria(flags); break;
    case "screenshot": await cmdScreenshot(flags); break;
    case "state": cmdState(flags); break;
    case "cleanup": cmdCleanup(flags); break;
    default:
      console.error(`Usage: control-guccibot.mjs <launch|doctor|click|fill|select|press|resize|aria|screenshot|state|cleanup> [--run-id <id>] [options]`);
      process.exit(2);
  }
} catch (err) {
  console.error(err.message || String(err));
  process.exit(1);
}
