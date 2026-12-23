#!/usr/bin/env node
// Agent-friendly verification CLI for GucciBot's real Preact UI (rust/app/ui) in headless Chromium via CDP.
// Zero external npm dependencies (uses Node 20.10+ built-in WebSocket, fetch, http, child_process).

import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync, appendFileSync } from "node:fs";
import { dirname, extname, join, resolve, sep } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
// What Rust does with the plugins, which the page tests use too.
import { outlookCards, seed, standIn, withoutSecrets } from "../../../../rust/app/look/plugins.mjs";
// The same for homes and devices.
import { firstStart, seedHomes, showHome, standInHomes } from "../../../../rust/app/look/homes.mjs";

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

const SCENARIOS = {
  default: {
    description: "Two bots (Potato with 3 seeded rules + 4 messages, Chef with 0 rules) on main.html.",
    page: "main",
    width: 900,
    height: 700,
  },
  approval: {
    description: "Claude Code runner with a pending Bash command approval card (Deny / Always allow / Allow once).",
    page: "main",
    width: 900,
    height: 700,
  },
  mail: {
    description: "Gmail connected with an answer card and a ready-to-send email draft card.",
    page: "main",
    width: 900,
    height: 760,
  },
  outlook: {
    description: "Outlook connected with an answer from mail and calendar, and an event card that's ready to add (Discard / Add).",
    page: "main",
    width: 900,
    height: 820,
  },
  plugins: {
    description: "The Plugins page with nothing connected. Sign-ins take about a second and work, unless `next` says otherwise.",
    page: "main",
    width: 1040,
    height: 760,
    open: "plugins",
  },
  "plugins-connected": {
    description: "The Plugins page with everything connected and two linked computers, one of which can't be reached.",
    page: "main",
    width: 1040,
    height: 760,
    open: "plugins",
  },
  "plugins-broken": {
    description: "The Plugins page with something wrong with each plugin, including an unreadable Notion connection and a refused link.",
    page: "main",
    width: 1040,
    height: 820,
    open: "plugins",
  },
  notion: {
    description: "Pending Notion change approval card (Cancel / Approve once).",
    page: "main",
    width: 900,
    height: 700,
  },
  "call-bar": {
    description: "Floating hands-free call bar (bar.html, rendered in a 420x180 viewport) in active listening state.",
    page: "bar",
    width: 420,
    height: 180,
  },
  skills: {
    description: "Claude Code runner with 1 owned skill (/release-check) and 1 shared private skill (/lint-fix).",
    page: "main",
    width: 900,
    height: 700,
  },
  "background-turn": {
    description: "Potato works on a message from Chef in its open chat, with a finished and a running step.",
    page: "main",
    width: 900,
    height: 700,
  },
  attachments: {
    description: "Chat composer with 1 attached draft image (Reference.png) ready for preview and removal.",
    page: "main",
    width: 900,
    height: 700,
  },
  "first-start": {
    description: "Nothing set up: where the bots should live, on this computer, on another one or on a server.",
    page: "main",
    width: 900,
    height: 700,
  },
  "account-start": {
    description: "The same as first-start, where the user can also sign in. The code is always 123456.",
    page: "main",
    width: 900,
    height: 700,
  },
  account: {
    description: "The Devices page of someone who signed in. Their account has two homes. `home --is knock` has a device ask to join.",
    page: "main",
    width: 1040,
    height: 760,
    open: "devices",
  },
  offered: {
    description: "The chat, and then a website opens a link to join a home with. It fills in the code on the Devices page.",
    page: "main",
    width: 900,
    height: 700,
  },
  devices: {
    description: "The Devices page: a phone and a tablet joined this computer, and it knows two homes.",
    page: "main",
    width: 1040,
    height: 760,
    open: "devices",
  },
  "home-devices": {
    description: "The Devices page of a computer that uses the bots on Cameron’s MacBook: the devices of that home, and its own.",
    page: "main",
    width: 1040,
    height: 760,
    open: "devices",
  },
  "home-plugins": {
    description: "The Plugins page of a device that uses the bots on Cameron’s MacBook. T3 Code, Gmail and Outlook can only be connected there.",
    page: "main",
    width: 1040,
    height: 760,
    open: "plugins",
  },
  elsewhere: {
    description: "The bots live on Cameron’s MacBook, which is connected. `home --is offline` takes it away.",
    page: "main",
    width: 900,
    height: 700,
  },
  away: {
    description: "The bots live on Cameron’s MacBook, which can't be reached.",
    page: "main",
    width: 900,
    height: 700,
  },
  "no-microphone": {
    description: "A computer without a microphone that uses the bots on Cameron’s MacBook. It only shows them.",
    page: "main",
    width: 900,
    height: 700,
  },
  "phone-start": {
    description: "A phone that hasn't joined a home yet. `Scan code` reads one, or nothing after `next --ends close`.",
    page: "main",
    width: 390,
    height: 844,
  },
  phone: {
    description: "A phone whose bots live on Cameron’s MacBook.",
    page: "main",
    width: 390,
    height: 844,
  },
};

/** As a home makes one: the code, and its address on the network. */
const offeredLink = "guccibot://join/7KQ4M2XP?at=192.168.1.20%3A4711";

const HELP = {
  _root: `control-guccibot.mjs — Drive and verify GucciBot's real Preact UI via headless Chromium + CDP.

Usage:
  control-guccibot.mjs <subcommand> [options]

Subcommands:
  launch          Start an isolated UI server + Chromium instance and wait until ready
  doctor          Read-only health check (PIDs, HTTP health, git SHA, CDP origin, UI errors)
  click           Click a visible control by --role/--name or --selector
  fill            Fill a textbox/input and dispatch real input + change events
  select          Choose an option on a <select> by value or visible label
  press           Send a keyboard event via CDP (Enter, Escape, Control+,, etc.)
  resize          Persistently resize the Chromium window (--width, --height)
  wait            Wait for a fixed duration (--ms) or until a selector is enabled (--selector)
  aria            Dump the full CDP accessibility tree (--out optional)
  screenshot      Capture a PNG screenshot via CDP (--out required)
  frames          Capture a sequence of PNG frames for animation/transition proof
  trace           Capture CDP Performance metrics and a Chrome DevTools trace JSON (--out required)
  state           Print/save persisted backend state and recorded IPC actions (--out optional)
  act             Dispatch a raw Act JSON payload (works in both Chromium and --native modes)
  next            Choose how the next sign-in or link ends (fail, refuse, hold, close or work)
  home            Say how the home in use can be reached (connected, connecting, offline, refused, fails), \`arrive\`, \`knock\` or \`offer\`
  scenarios       List built-in named verification scenarios in JSON
  cleanup         Stop only this run's PIDs and remove its disposable run dir (supports --dry-run)

Run \`control-guccibot.mjs <subcommand> --help\` for detailed flags and examples.`,
  launch: `Usage: control-guccibot.mjs launch --run-id <id> [options]

Options:
  --run-id <id>        Unique session identifier (default: auto-generated)
  --native             Launch the real native Tauri binary via \`cargo run -p guccibot\` (macOS/Windows only)
  --demo <name>        With --native, pass \`--demo <name>\` (e.g. chat, settings, call) to avoid T3 Code
  --scenario <name>    Built-in seed scenario: ${Object.keys(SCENARIOS).join(", ")} (default: default)
  --page <main|bar>    Override page to load (default: scenario's page)
  --seed <path>        Custom View JSON file (default: rust/app/look/two-bots.json)
  --width <px>         Initial window width (default: scenario width)
  --height <px>        Initial window height (default: scenario height)
  --open <panel>       Initial panel (settings, devices, plugins, plugins:gmail, profile, vault, rules, rounds, roundAdd, newBot)
  --runner <runner>    Override runner (t3Code, claude, codex, antigravity)`,
  doctor: `Usage: control-guccibot.mjs doctor --run-id <id>
Read-only check: verifies live PIDs, HTTP /health, git HEAD match, CDP origin, and zero UI errors.`,
  click: `Usage: control-guccibot.mjs click --run-id <id> (--role <role> [--name <name>] | --selector <css>)
Clicks a visible element. Errors with recovery hints if the element is missing or disabled.`,
  fill: `Usage: control-guccibot.mjs fill --run-id <id> (--role <role> [--name <name>] | --selector <css>) --value <text>`,
  select: `Usage: control-guccibot.mjs select --run-id <id> (--role <role> [--name <name>] | --selector <css>) --value <valOrLabel>`,
  press: `Usage: control-guccibot.mjs press --run-id <id> --key <Key>   (e.g. Enter, Escape, Control+,)`,
  resize: `Usage: control-guccibot.mjs resize --run-id <id> --width <px> --height <px>`,
  wait: `Usage: control-guccibot.mjs wait --run-id <id> [--ms <700>] [--selector <css> --enabled]`,
  aria: `Usage: control-guccibot.mjs aria --run-id <id> [--out <path>]`,
  screenshot: `Usage: control-guccibot.mjs screenshot --run-id <id> --out <path>`,
  frames: `Usage: control-guccibot.mjs frames --run-id <id> --out-dir <dir> [--count <5>] [--interval-ms <150>]`,
  trace: `Usage: control-guccibot.mjs trace --run-id <id> --out <path> [--duration-ms <800>]
Captures CDP Performance.getMetrics + Chrome trace events (loadable in chrome://tracing or Perfetto).`,
  state: `Usage: control-guccibot.mjs state --run-id <id> [--out <path>]`,
  act: `Usage: control-guccibot.mjs act --run-id <id> --json '{"do":"chooseTheme","theme":"light"}'
Dispatches a real Act payload to either the Chromium IPC bridge or a --native debug desktop instance.`,
  next: `Usage: control-guccibot.mjs next --run-id <id> --ends <fail|decline|refuse|hold|close|work>
Chooses how the next sign-in, link, send or add ends, once. Without it they work after about a second.
  fail     It takes too long, or the other side can't be reached
  decline  The user says no in the browser
  refuse   The other side says no
  hold     It keeps waiting until it's cancelled in the UI
  close    The user closes the choice of a file or the camera (Gmail and Scan code)
  work     Forget what was chosen before`,
  home: `Usage: control-guccibot.mjs home --run-id <id> --is <connected|connecting|offline|refused|fails|arrive|knock|offer> [--why <text>] [--fix <join|updateHere|updateHome>] [--link <guccibot://join/…>]
Changes what the app says about the home in use. With \`fails\` it stays connected, but whatever the user does fails with --why, until \`connected\`. \`arrive\` has another device use the code that shows. \`knock\` has one ask to join. \`offer\` has a website open a link to join with.`,
  scenarios: `Usage: control-guccibot.mjs scenarios
Prints available built-in --scenario names and descriptions as JSON.`,
  cleanup: `Usage: control-guccibot.mjs cleanup --run-id <id> [--dry-run]
Kills only the exact PIDs recorded in session.json, with their own helpers, and removes its run dir (guccibot-verify-<run-id> in the temp folder).
Never removes evidence under build/verify-guccibot/<run-id>/. Use --dry-run to preview.`,
};

function findBrowser() {
  return [
    process.env.CHROME,
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
    // Edge is on every Windows PC, and the user's own browser is more likely Chrome.
    "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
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
  return join(process.platform === "win32" ? tmpdir() : "/tmp", `guccibot-verify-${runId}`);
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
    if (a === "-h" || a === "--help") {
      flags.help = true;
    } else if (a.startsWith("--")) {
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
  if (!runId) {
    throw new Error('Missing --run-id <id>. Pass the run ID printed by `launch`, e.g. `--run-id verify-1`.');
  }
  const dir = runDirFor(runId);
  const path = join(dir, "session.json");
  if (!existsSync(path)) {
    throw new Error(
      `No active session for run-id "${runId}" (${path} not found). ` +
      `Next step: start one with \`control-guccibot.mjs launch --run-id ${runId}\`.`
    );
  }
  return JSON.parse(readFileSync(path, "utf8"));
}

// ---------- Scenario seeding & stateful Tauri IPC bridge ----------

function applyScenario(view, scenario) {
  const botId = view.current;
  if (scenario === "approval") {
    view.agents = {
      runner: "claude",
      switchBlocked: false,
      providers: [],
      found: "Claude Code 2.1.352",
      problem: null,
      computer: "askEveryTime",
      approvals: [
        {
          thread: "t-1",
          request: "req-1",
          title: "Potato",
          tool: "Bash",
          input: "git status --short",
          about: "Check working tree status before opening a PR.",
          note: null,
          always: "git status",
        },
      ],
    };
  } else if (scenario === "mail") {
    view.agents = {
      ...view.agents,
      runner: "claude",
      found: "Claude Code 2.1.352",
    };
    view.mail = {
      ...view.mail,
      news: [],
      cards: [
        {
          id: "mail-1",
          bot: botId,
          service: "gmail",
          note: {
            is: "answer",
            text: "Anna Berg asks whether you're free for lunch on Thursday at 12:30 by the canal.",
            letters: [
              {
                id: "l-1",
                from: "Anna Berg <anna@example.com>",
                subject: "Lunch on Thursday?",
                at: 1797685320000,
              },
            ],
            events: [],
          },
        },
        {
          id: "mail-2",
          bot: botId,
          service: "gmail",
          note: {
            is: "draft",
            to: ["anna@example.com"],
            subject: "Re: Lunch on Thursday?",
            body: "Hi Anna,\n\nYes, Thursday at 12:30 works for me.\n\nSee you then!",
            stage: { is: "ready" },
          },
        },
      ],
    };
  } else if (scenario === "outlook") {
    view.mail.cards = outlookCards(botId);
  } else if (scenario === "notion") {
    view.notion = {
      id: "notion-1",
      bot: botId,
      check_first: false,
      preview: "Append to page 'Weekly Notes':\n- Shipped verify-guccibot skill",
    };
  } else if (scenario === "call-bar") {
    view.isHandsFree = true;
    view.phase = { is: "listening" };
    view.mood = "listening";
    view.status = "Listening";
  } else if (scenario === "skills") {
    view.agents = {
      ...view.agents,
      runner: "claude",
      found: "Claude Code 2.1.352",
    };
  } else if (scenario === "background-turn") {
    const step = "Running a command";
    Object.assign(view.bots.find((bot) => bot.id === botId), { activity: "working", turn: "working", step });
    Object.assign(view, { mood: "thinking", status: step });
    const line = { createdAt: view.lines.at(-1).createdAt, images: [], imageCount: 0 };
    view.lines.push({ ...line, id: 5, kind: { type: "note" }, text: "Chef sent: “Check the build before lunch.”" },
      { ...line, id: 6, text: "", kind: { type: "activity", name: [
        { run: "r", id: "1", tool: "read", status: "succeeded" }, { run: "r", id: "2", tool: "command", status: "running" },
      ] } });
  } else if (scenario === "attachments") {
    view.draft.images = [{ id: "sample", name: "Reference.png" }];
  } else if (["first-start", "account-start"].includes(scenario)) {
    return firstStart(view);
  }
}

function createInitialState(seedPath, scenario, runnerOverride) {
  const view = JSON.parse(readFileSync(seedPath, "utf8"));
  const isConnected = view.isConnected, how = { "plugins-connected": "connected", "plugins-broken": "broken", mail: "connected", outlook: "connected" }[scenario];
  const plugins = seed(view, how);
  if (!scenario?.includes("plugins")) view.isConnected = isConnected;
  let full;
  if (scenario && scenario !== "default") {
    full = applyScenario(view, scenario);
  }
  if (runnerOverride && view.agents) {
    view.agents.runner = runnerOverride;
    view.agents.found = runnerOverride === "t3Code" ? null
      : runnerOverride === "claude" ? "Claude Code 2.1.352"
      : runnerOverride === "codex" ? "Codex 0.179.0"
      : "Antigravity ACP";
  }
  for (const bot of view.bots) {
    bot.thread ??= crypto.randomUUID();
    bot.archivedChats ??= [];
    bot.autoChats ??= false;
  }
  const skillsByBot = Object.fromEntries(
    view.bots.map((b) => [
      b.id,
      scenario === "skills" && b.id === view.current
        ? {
            owned: [{ name: "release-check", description: "Verify release checklist before tagging" }],
            private: [{ name: "lint-fix", description: "Run formatter and lint checks" }],
            enabled: ["release-check"],
          }
        : { owned: [], private: [], enabled: [] },
    ])
  );
  return {
    view,
    nextLineId: (view.lines?.reduce((m, l) => Math.max(m, l.id || 0), 0) ?? 0) + 1,
    nextRuleId: 100,
    nextRoundId: 100,
    nextGrantId: 100,
    nextBotId: 100,
    linesByBot: Object.fromEntries(
      view.bots.map((b) => [b.id, b.id === view.current ? [...(view.lines ?? [])] : []])
    ),
    draftsByBot: Object.fromEntries(view.bots.map((b) => [b.id, ""])),
    skillsByBot,
    secrets: {},
    grantsByBot: {},
    linksByBot: {},
    notion: plugins.notion,
    elevenlabs: plugins.elevenlabs,
    homes: seedHomes({ devices: "devices", elsewhere: "elsewhere", "home-devices": "elsewhere", "home-plugins": "elsewhere", "no-microphone": "elsewhere", away: "elsewhere", phone: "elsewhere", "phone-start": "phone" }[scenario], { "account-start": "out", account: "in" }[scenario]),
    // What each home shows, and whether the one in use has shown anything yet.
    views: { full },
    isWaiting: scenario === "phone-start",
    next: null,
    errors: [],
  };
}

function applyAct(state, act, plugins) {
  if (plugins.act(act)) return;
  const v = state.view;
  const bot = (id) => v.bots.find((b) => b.id === (id ?? v.current));
  switch (act.do) {
    case "autoChats":
      if (act.bot === v.current) bot().autoChats = act.on;
      break;
    case "newChat":
    case "deleteHistory": {
      if (act.bot !== v.current) break;
      const owner = bot();
      if (act.do === "deleteHistory" && act.archived !== (act.thread !== owner.thread)) break;
      if (act.thread !== owner.thread) {
        if (act.do === "deleteHistory") owner.archivedChats = owner.archivedChats.filter((chat) => chat.thread !== act.thread);
        break;
      }
      if (act.do === "newChat") {
        const title = v.lines.find((line) => line.kind.type === "user")?.text ?? "Earlier chat";
        owner.archivedChats.unshift({ thread: owner.thread, title });
      }
      owner.thread = crypto.randomUUID();
      v.lines = state.linesByBot[v.current] = [];
      v.earlier = null;
      break;
    }
    case "switchTo": {
      if (bot(act.id)) {
        state.linesByBot[v.current] = [...v.lines];
        state.draftsByBot[v.current] = v.draft.text;
        v.current = act.id;
        v.lines = [...(state.linesByBot[act.id] ?? [])];
        v.draft.text = state.draftsByBot[act.id] ?? "";
        v.draft.revision = (v.draft.revision ?? 0) + 1;
        const { turn, step } = bot(act.id);
        if (v.phase.is === "ready") {
          v.mood = turn ? "thinking" : "awake";
          v.status = step ?? "Hold Ctrl+Alt+Space to talk";
        }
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
    case "decide": {
      if (v.agents?.approvals) {
        v.agents.approvals = v.agents.approvals.filter(
          (a) => !(a.thread === act.thread && a.request === act.request)
        );
      }
      if (act.answer === "always") {
        const b = bot(v.current);
        if (b) {
          b.rules.push({
            id: String(state.nextRuleId++),
            text: "git status",
            isOn: true,
            addedBy: { type: "user" },
            addedAt: Date.now(),
            kind: "allowAutomatically",
            allows: { tool: "Bash", command: "git status" },
          });
        }
      }
      break;
    }
    case "decideNotion": {
      if (v.notion?.id === act.id) v.notion = null;
      break;
    }
    case "startCall": {
      v.isHandsFree = true;
      v.isMuted = false;
      v.phase = { is: "listening" };
      v.mood = "listening";
      v.status = "Listening";
      break;
    }
    case "hangUp":
    case "endCall": {
      v.isHandsFree = false;
      v.isMuted = false;
      v.phase = { is: "ready" };
      v.mood = "awake";
      v.status = "Hold Ctrl+Alt+Space to talk";
      break;
    }
    case "toggleMute":
    case "mute": {
      v.isMuted = !v.isMuted;
      v.status = v.isMuted ? "Muted" : "Listening";
      break;
    }
    case "chooseAppearance": {
      Object.assign(v.bots.find((it) => it.id === act.id), act.appearance);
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
        const schedule = act.schedule ?? null;
        const now = new Date();
        const next = new Date(now);
        if (schedule) {
          if (schedule.kind === "weekly") {
            const day = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].indexOf(schedule.weekday);
            next.setDate(next.getDate() + (day - now.getDay() + 7) % 7);
          }
          next.setHours(schedule.hour ?? now.getHours(), schedule.minute, 0, 0);
        }
        if (next <= now) next.setMinutes(next.getMinutes() + act.minutes);
        const timing = { minutes: act.minutes, schedule, next: next.getTime() };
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
              runIn: act.runIn ?? "chat",
              access: act.access ?? null,
              ...timing,
              weekday: undefined,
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
            runIn: act.runIn ?? "chat",
            access: act.access ?? null,
            ...timing,
            paused: false,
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
    case "setBotHome": {
      const b = bot(act.bot);
      if (b) b.home = act.environment || null;
      break;
    }
    case "choosePause": v.pause = act.pause; break;
    case "chooseSpeed": v.speed = act.speed; break;
    case "chooseAlerts": v.alerts = act.alerts; break;
    case "chooseTheme": v.theme = act.theme; break;
    case "chooseAppIcon": v.appIcon = act.icon; break;
    case "keepReady": v.keepsReady = !!act.on; break;
    case "speakUp": v.speaksUp = !!act.on; break;
    case "dismissProblem": v.problem = null; break;
    case "setTag": {
      const b = bot(act.id);
      if (b) b.tag = act.tag?.trim() || null;
      break;
    }
    case "make": {
      const id = `bot-${state.nextBotId++}`;
      const newBot = {
        id,
        thread: crypto.randomUUID(),
        autoChats: false,
        archivedChats: [],
        name: String(act.name || "").trim(),
        job: String(act.job || "").trim(),
        voice: act.voice || "Harper",
        speed: null,
        shape: act.appearance?.shape ?? 0,
        color: act.appearance?.color ?? 0,
        icon: null,
        attention: null,
        group: null,
        rounds: [],
        away: false,
        rules: [],
        replies: { today: { user: 0, bots: 0 }, month: { user: 0, bots: 0 } },
      };
      v.bots.push(newBot);
      state.linesByBot[id] = [];
      state.draftsByBot[id] = "";
      state.skillsByBot[id] = { owned: [], private: [], enabled: [] };
      v.current = id;
      v.lines = [];
      v.draft.text = "";
      v.draft.revision = (v.draft.revision ?? 0) + 1;
      break;
    }
    case "removeImage": {
      v.draft.images = (v.draft.images ?? []).filter((img) => img.id !== act.id);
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
  const scenario = flags.scenario || "default";
  const sc = SCENARIOS[scenario];
  if (!sc) {
    console.error(`Unknown scenario "${scenario}". Run \`control-guccibot.mjs scenarios\` to list valid names.`);
    process.exit(1);
  }
  const pageName = flags.page || sc.page;
  const seedPath = resolve(flags.seed || DEFAULT_SEED);
  const width = Number(flags.width || sc.width);
  const height = Number(flags.height || sc.height);
  const initialOpen = flags.open || sc.open || null;
  const runnerOverride = flags.runner || null;
  const runDir = runDirFor(runId);
  const profileDir = join(runDir, "chrome-profile");
  const statePath = join(runDir, "state.json");
  const actionsPath = join(runDir, "actions.ndjson");
  const sessionPath = join(runDir, "session.json");
  const gitSha = currentGitSha();

  mkdirSync(profileDir, { recursive: true });
  const state = createInitialState(seedPath, scenario, runnerOverride);
  if (scenario === "offered") state.homes.offered = offeredLink;
  if (scenario === "phone") state.homes.here = null;
  if (scenario === "no-microphone") Object.assign(state.view, { hasMicrophone: false, hasHotkey: false, canDictate: false });
  state.homes.canScan = ["phone", "phone-start"].includes(scenario);
  if (scenario === "away") Object.assign(state.homes.list[0], { standing: { is: "offline", since: new Date(Date.now() - 600_000).toISOString() }, invite: null, devices: null });
  // Only a phone has a home from the start whose view isn't the seed's own.
  if (state.homes.current !== "this") state.views.at = state.homes.current;
  const persist = () => writeFileSync(statePath, JSON.stringify(state, null, 2));
  const recordAction = (entry) => appendFileSync(actionsPath, JSON.stringify({ ts: new Date().toISOString(), ...entry }) + "\n");
  persist();

  const sseClients = new Set();
  const broadcast = (event, payload) => {
    const chunk = `data: ${JSON.stringify({ event, payload })}\n\n`;
    for (const res of sseClients) res.write(chunk);
  };

  const shown = () => (state.isWaiting ? null : state.view);
  const plugins = standIn(state, { changed: (what) => {
    persist();
    broadcast(what, what === "view" ? shown() : state.elevenlabs);
  } });
  const homes = standInHomes(state, {
    changed: () => {
      persist();
      broadcast("homes", state.homes);
    },
    moved: (id) => {
      state.isWaiting = id === null;
      showHome(state.view, id, state.views);
      persist();
      broadcast("view", shown());
    },
  });

  const server = createServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    if (url.pathname === "/health") {
      res.setHeader("content-type", "application/json");
      return res.end(JSON.stringify({ ok: true, runId, gitSha, runDir, scenario, page: pageName, errors: state.errors.length }));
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
    if (url.pathname === "/__next" && req.method === "POST") {
      const ends = url.searchParams.get("ends");
      state.next = ends === "work" ? null : ends;
      persist();
      return res.end();
    }
    if (url.pathname === "/__home" && req.method === "POST") {
      const { is, why, fix, link } = Object.fromEntries(url.searchParams);
      if (!["arrive", "knock", "offer"].includes(is) && (!state.homes.current || state.homes.current === "this")) {
        res.writeHead(400);
        return res.end();
      }
      state.breaks = is === "fails" ? why || "Can’t reach Cameron’s MacBook now, so nothing was changed. Try again when it’s back." : null;
      if (is === "fails") return res.end();
      if (is === "arrive") homes.arrive();
      else if (is === "knock") homes.knock();
      else if (is === "offer") homes.offer(link || offeredLink);
      else homes.stand({ is, ...(is === "connected" && { route: "local" }), ...(is === "offline" && { since: new Date().toISOString() }), ...(why && { why }), ...(fix && { fix }) });
      return res.end();
    }
    if (url.pathname === "/__invoke" && req.method === "POST") {
      let raw = "";
      req.on("data", (c) => (raw += c));
      req.on("end", async () => {
        try {
          const { command, args } = JSON.parse(raw || "{}");
          recordAction({ command, args: withoutSecrets(args) });
          if (state.breaks && !["view", "homes", "report", "update_state", "elevenlabs_settings", "show_sidebar"].includes(command)) {
            res.writeHead(400, { "content-type": "application/json" });
            return res.end(JSON.stringify({ error: state.breaks }));
          }
          const work = plugins.commands[command] ?? homes.commands[command];
          if (work) {
            try {
              const result = await work(args ?? {});
              persist();
              if (command === "pick_gmail_client") broadcast("view", shown());
              res.writeHead(200, { "content-type": "application/json" });
              return res.end(JSON.stringify({ result }));
            } catch (error) {
              if (typeof error !== "string") throw error;
              res.writeHead(400, { "content-type": "application/json" });
              return res.end(JSON.stringify({ error }));
            }
          }
          let result = null;
          switch (command) {
            case "view":
              result = shown();
              break;
            case "act":
              applyAct(state, args.act, plugins);
              persist();
              broadcast("view", shown());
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
              for (const id of Object.keys(state.linksByBot)) {
                state.linksByBot[id] = state.linksByBot[id].filter((name) => name !== args.name);
              }
              for (const id of Object.keys(state.grantsByBot)) {
                state.grantsByBot[id] = state.grantsByBot[id].filter((g) => g.name !== name);
              }
              persist();
              result = Object.keys(state.secrets).sort();
              break;
            }
            case "forget_secret": {
              delete state.secrets[args.name];
              for (const id of Object.keys(state.linksByBot)) {
                state.linksByBot[id] = state.linksByBot[id].filter((name) => name !== args.name);
              }
              for (const id of Object.keys(state.grantsByBot)) {
                state.grantsByBot[id] = state.grantsByBot[id].filter((g) => g.name !== args.name);
              }
              persist();
              result = Object.keys(state.secrets).sort();
              break;
            }
            case "vault_links":
              result = state.linksByBot[args.bot] ?? [];
              break;
            case "set_vault_link": {
              const list = (state.linksByBot[args.bot] ?? []).filter((name) => name !== args.name);
              if (args.linked && state.secrets[args.name]) list.push(args.name);
              state.linksByBot[args.bot] = list;
              persist();
              result = list;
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
            case "bot_notes":
              result = [];
              break;
            case "round_skills": {
              const s = state.skillsByBot[state.view.current] ?? { owned: [], private: [], enabled: [] };
              result = [...s.owned, ...s.private].filter((item) => s.enabled.includes(item.name));
              break;
            }
            case "skill_connections":
              result = state.skillsByBot[args.bot] ?? { private: [], owned: [], enabled: [] };
              break;
            case "set_skill": {
              const s = (state.skillsByBot[args.bot] ??= { private: [], owned: [], enabled: [] });
              s.enabled = args.on
                ? [...new Set([...s.enabled, args.name])]
                : s.enabled.filter((n) => n !== args.name);
              persist();
              result = null;
              break;
            }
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
    if (url.pathname === "/" || url.pathname === "/main.html" || url.pathname === "/bar.html") {
      const targetScript = url.pathname === "/bar.html" ? "/bar.js" : "/main.js";
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      return res.end(`<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content">
<title>GucciBot</title>
<link rel="stylesheet" href="/style.css">
<script>${buildBridgeScript(initialOpen)}</script>
<script type="module" src="${targetScript}"></script>
<body></body>
</html>`);
    }
    if (url.pathname.startsWith("/__asset/")) {
      // Tiny valid 1x1 PNG so image attachment previews load cleanly in headless Chromium.
      const png = Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
        "base64"
      );
      res.writeHead(200, { "content-type": "image/png" });
      return res.end(png);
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
  const appUrl = `http://127.0.0.1:${httpPort}/${pageName}.html`;

  const browser = findBrowser();
  if (!browser) {
    console.error("No Chromium/Chrome/Edge binary found. Next step: install Chromium or set CHROME=/path/to/browser.");
    process.exit(1);
  }

  const chrome = spawn(
    browser,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-first-run",
      "--no-sandbox",
      "--disable-component-update",
      "--disable-background-networking",
      "--remote-debugging-port=0",
      "--remote-debugging-address=127.0.0.1",
      `--user-data-dir=${profileDir}`,
      `--window-size=${width},${height}`,
      appUrl,
    ],
    { stdio: ["ignore", "pipe", "pipe"] }
  );

  const portFile = join(profileDir, "DevToolsActivePort");
  let cdpPort = null;
  let stderrBuf = "";
  chrome.stderr.on("data", (chunk) => {
    stderrBuf += chunk.toString();
    const m = /DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)\//.exec(stderrBuf);
    if (m) cdpPort = Number(m[1]);
  });

  const deadline = Date.now() + (process.platform === "win32" ? 45000 : 15000);
  while (!cdpPort && chrome.exitCode === null && chrome.signalCode === null && Date.now() < deadline) {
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
    scenario,
    page: pageName,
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

/** Node 20 has WebSocket behind a flag, which only counts at the start. */
function withWebSocket() {
  if (globalThis.WebSocket || process.execArgv.includes("--experimental-websocket")) return;
  const { status } = spawnSync(process.execPath, ["--experimental-websocket", "--no-warnings", ...process.argv.slice(1)], { stdio: "inherit" });
  process.exit(status ?? 1);
}

async function withCdp(session, fn) {
  const res = await fetch(`http://127.0.0.1:${session.cdpPort}/json/list`);
  const targets = await res.json();
  const page = targets.find((t) => t.type === "page" && t.url.startsWith(`http://127.0.0.1:${session.httpPort}`))
    ?? targets.find((t) => t.type === "page");
  if (!page?.webSocketDebuggerUrl) {
    throw new Error(
      `No CDP page target found on port ${session.cdpPort}. ` +
      `Next step: run \`control-guccibot.mjs doctor --run-id ${session.runId}\` or relaunch.`
    );
  }
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok, fail) => {
    ws.addEventListener("open", ok, { once: true });
    ws.addEventListener("error", (e) => fail(new Error(`CDP WebSocket error: ${e.message ?? e}`)), { once: true });
  });
  let seq = 1;
  const pending = new Map();
  const eventHandlers = new Map();
  ws.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const { ok, fail } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) fail(new Error(`CDP ${msg.error.message}`));
      else ok(msg.result);
    } else if (msg.method && eventHandlers.has(msg.method)) {
      for (const h of eventHandlers.get(msg.method)) h(msg.params);
    }
  });
  const send = (method, params = {}) =>
    new Promise((ok, fail) => {
      const id = seq++;
      pending.set(id, { ok, fail });
      ws.send(JSON.stringify({ id, method, params }));
    });
  const on = (method, handler) => {
    if (!eventHandlers.has(method)) eventHandlers.set(method, new Set());
    eventHandlers.get(method).add(handler);
  };
  try {
    return await fn(send, page, on);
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
      if (!el) throw new Error("No element matching selector: " + ${JSON.stringify(flags.selector)} + ". Run \`aria --run-id ...\` to inspect visible controls.");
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
        throw new Error("No visible element with role=" + wantRole + " name=" + JSON.stringify(wantName) + ". Visible " + wantRole + "s: " + JSON.stringify(seen) + ". Next step: run \`aria\` to inspect the current UI.");
      }
      return match;
    })()`;
  }
  throw new Error("Provide either --role <role> [--name <name>] or --selector <css>. Run with --help for examples.");
}

// ---------- CLI Commands ----------

async function nativeFetch(session, path, options = {}) {
  const res = await fetch(`http://127.0.0.1:${session.nativePort}${path}`, {
    ...options,
    headers: {
      authorization: `Bearer ${session.nativeToken}`,
      ...(options.body ? { "content-type": "application/json" } : {}),
      ...options.headers,
    },
  });
  if (!res.ok) throw new Error(`Native bridge ${path} returned HTTP ${res.status}`);
  return res.json();
}

async function cmdLaunchNative(runId, flags) {
  if (process.platform === "linux") {
    throw new Error(
      "Native GucciBot (`--native`) targets macOS and Windows (`rfd` does not build on Linux). " +
      "Next step: omit `--native` on Linux to use the headless Chromium UI harness."
    );
  }
  const runDir = runDirFor(runId);
  const sessionPath = join(runDir, "session.json");
  const nativeFile = join(runDir, "native.json");
  if (existsSync(sessionPath)) {
    const existing = JSON.parse(readFileSync(sessionPath, "utf8"));
    if (pidAlive(existing.nativePid || existing.serverPid)) {
      throw new Error(`Session "${runId}" is already running. Use another --run-id or run cleanup.`);
    }
    rmSync(runDir, { recursive: true, force: true });
  }
  mkdirSync(runDir, { recursive: true });

  const cargoArgs = ["run", "-q", "-p", "guccibot"];
  if (flags.demo) cargoArgs.push("--", "--demo", String(flags.demo));
  const env = { ...process.env, GUCCIBOT_VERIFY_FILE: nativeFile };
  if (process.platform === "win32") env.APPDATA = join(runDir, "appdata");

  const child = spawn("cargo", cargoArgs, {
    cwd: join(REPO_ROOT, "rust"),
    env,
    detached: true,
    stdio: "ignore",
  });
  child.unref();

  const deadline = Date.now() + 120000;
  while (!existsSync(nativeFile) && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 250));
  }
  if (!existsSync(nativeFile)) {
    throw new Error(`Timed out waiting for native GucciBot to write ${nativeFile}.`);
  }
  const info = JSON.parse(readFileSync(nativeFile, "utf8"));
  const session = {
    mode: "native",
    runId,
    demo: flags.demo || null,
    gitSha: currentGitSha(),
    nativePid: info.pid,
    nativePort: info.port,
    nativeToken: info.token,
    version: info.version,
    runDir,
    evidenceDir: evidenceDirFor(runId),
    startedAt: new Date().toISOString(),
  };
  writeFileSync(sessionPath, JSON.stringify(session, null, 2));

  let ready = false;
  while (!ready && Date.now() < deadline) {
    try {
      const h = await nativeFetch(session, "/health");
      ready = h.ok && (h.mainWindow || h.barWindow);
    } catch {
      ready = false;
    }
    if (!ready) await new Promise((r) => setTimeout(r, 200));
  }
  if (!ready) {
    throw new Error(`Native GucciBot did not open a window before timeout. Run \`cleanup --run-id ${runId}\`.`);
  }
  console.log(JSON.stringify({
    status: "ready",
    mode: "native",
    runId: session.runId,
    demo: session.demo,
    nativePid: session.nativePid,
    nativePort: session.nativePort,
    version: session.version,
    runDir: session.runDir,
    evidenceDir: session.evidenceDir,
    gitSha: session.gitSha,
  }, null, 2));
}

async function cmdLaunch(flags) {
  const runId = flags["run-id"] || `r${Date.now().toString(36)}`;
  if (flags.native) return cmdLaunchNative(runId, flags);
  const scenario = flags.scenario || "default";
  if (!SCENARIOS[scenario]) {
    throw new Error(`Unknown --scenario "${scenario}". Valid scenarios: ${Object.keys(SCENARIOS).join(", ")}.`);
  }
  const runDir = runDirFor(runId);
  const sessionPath = join(runDir, "session.json");
  if (existsSync(sessionPath)) {
    const existing = JSON.parse(readFileSync(sessionPath, "utf8"));
    if (pidAlive(existing.serverPid)) {
      throw new Error(
        `Session "${runId}" is already running (PID ${existing.serverPid}). ` +
        `Next step: pick another --run-id or run \`control-guccibot.mjs cleanup --run-id ${runId}\`.`
      );
    }
    rmSync(runDir, { recursive: true, force: true });
  }
  mkdirSync(runDir, { recursive: true });

  const daemonArgs = [fileURLToPath(import.meta.url), "__daemon", "--run-id", runId, "--scenario", scenario];
  for (const k of ["page", "seed", "width", "height", "open", "runner"]) {
    if (flags[k]) daemonArgs.push(`--${k}`, String(flags[k]));
  }
  const logPath = join(runDir, "daemon.log");
  const log = openSync(logPath, "w", 0o600);
  let child;
  try {
    child = spawn(process.execPath, daemonArgs, {
      detached: true,
      windowsHide: true,
      stdio: ["ignore", "ignore", log],
    });
  } finally {
    closeSync(log);
  }
  child.unref();

  // A cold Windows PC scans the browser first.
  const deadline = Date.now() + (process.platform === "win32" ? 60000 : 20000);
  while (!existsSync(sessionPath) && child.exitCode === null && child.signalCode === null && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 100));
  }
  if (!existsSync(sessionPath)) {
    const reason = child.signalCode ?? (child.exitCode === null ? "timeout" : `exit ${child.exitCode}`);
    const detail = readFileSync(logPath, "utf8").trim().slice(-3000);
    throw new Error(`Verification daemon failed to start (${reason}). ${detail || "Check CHROME and the browser installation."}`);
  }
  const session = JSON.parse(readFileSync(sessionPath, "utf8"));
  const readyCheck = session.page === "bar"
    ? `!!document.querySelector(".bar")`
    : `!!document.querySelector(".window") && !!document.querySelector("header")`;

  let ready = false;
  while (!ready && Date.now() < deadline) {
    try {
      ready = await withCdp(session, (send) => evalJs(send, readyCheck));
    } catch {
      ready = false;
    }
    if (!ready) await new Promise((r) => setTimeout(r, 150));
  }
  if (!ready) {
    const statePath = join(runDir, "state.json");
    const errors = existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")).errors : [];
    throw new Error(
      `GucciBot UI (${session.page}) did not reach ready state before timeout. ` +
      (errors.length ? `UI errors: ${JSON.stringify(errors)}. ` : "") +
      `Next step: run \`control-guccibot.mjs cleanup --run-id ${runId}\`.`
    );
  }

  console.log(JSON.stringify({
    status: "ready",
    runId: session.runId,
    scenario: session.scenario,
    page: session.page,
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
  const session = loadSession(runId);
  if (session.mode === "native") {
    const checks = {
      nativeAlive: pidAlive(session.nativePid),
      httpHealthy: false,
      windowReady: false,
      gitShaMatch: session.gitSha === currentGitSha(),
    };
    if (checks.nativeAlive) {
      try {
        const h = await nativeFetch(session, "/health");
        checks.httpHealthy = h.ok === true && h.pid === session.nativePid;
        checks.windowReady = !!(h.mainWindow || h.barWindow);
      } catch {}
    }
    const ok = Object.values(checks).every(Boolean);
    console.log(JSON.stringify({
      ok,
      mode: "native",
      runId,
      nativePid: session.nativePid,
      nativePort: session.nativePort,
      gitSha: session.gitSha,
      checks,
    }, null, 2));
    if (!ok) process.exit(1);
    return;
  }
  const checks = {
    serverAlive: pidAlive(session.serverPid),
    chromeAlive: pidAlive(session.chromePid),
    gitShaMatch: false,
    httpHealthy: false,
    cdpOriginMatch: false,
    noUiErrors: false,
  };
  if (!checks.serverAlive || !checks.chromeAlive) {
    console.log(JSON.stringify({
      ok: false,
      runId,
      checks,
      recovery: `Run \`control-guccibot.mjs cleanup --run-id ${runId}\` and relaunch.`,
    }, null, 2));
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
    scenario: session.scenario,
    page: session.page,
    url: session.url,
    gitSha: health.gitSha,
    runDir: session.runDir,
    evidenceDir: session.evidenceDir,
    checks,
    ...(ok ? {} : { recovery: `Inspect failed checks above; if gitShaMatch is false or UI errors occurred, run cleanup and relaunch.` }),
  }, null, 2));
  if (!ok) process.exit(1);
}

async function cmdClick(flags) {
  const session = loadSession(flags["run-id"]);
  const locator = buildLocatorExpr(flags);
  const info = await withCdp(session, async (send) => {
    return evalJs(send, `(async () => {
      const el = ${locator};
      if (el.disabled) {
        throw new Error("Matched element is disabled (note: Approval and Mail cards have a 600ms settling guard). Next step: run \`wait --run-id ${session.runId} --ms 700\` and retry.");
      }
      el.scrollIntoView({ block: "center" });
      el.click();
      await new Promise((r) => setTimeout(r, 150));
      return { tag: el.tagName.toLowerCase(), text: (el.innerText || el.getAttribute("aria-label") || "").trim().slice(0, 80) };
    })()`);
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
      el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: el.value }));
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
      if (!opt) {
        const avail = [...el.options].map((o) => o.value + " (" + o.textContent.trim() + ")");
        throw new Error("Option not found: " + ${JSON.stringify(value)} + ". Available: " + JSON.stringify(avail));
      }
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
  if (!key) throw new Error("--key is required (e.g. Enter, Escape, Control+,).");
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
  if (!width || !height) throw new Error("--width and --height are required.");
  await withCdp(session, async (send, page) => {
    const { windowId } = await send("Browser.getWindowForTarget", { targetId: page.id });
    await send("Browser.setWindowBounds", { windowId, bounds: { width, height } });
    await new Promise((r) => setTimeout(r, 150));
  });
  console.log(JSON.stringify({ ok: true, action: "resize", width, height }));
}

async function cmdWait(flags) {
  const session = loadSession(flags["run-id"]);
  const ms = Number(flags.ms || 700);
  if (flags.selector) {
    const wantEnabled = !!flags.enabled;
    const deadline = Date.now() + Math.max(ms, 2000);
    let matched = false;
    while (!matched && Date.now() < deadline) {
      matched = await withCdp(session, (send) =>
        evalJs(send, `(() => {
          const el = document.querySelector(${JSON.stringify(flags.selector)});
          return !!el && (${!wantEnabled} || !el.disabled);
        })()`)
      );
      if (!matched) await new Promise((r) => setTimeout(r, 100));
    }
    if (!matched) {
      throw new Error(`Timed out waiting for selector "${flags.selector}"${wantEnabled ? " to become enabled" : ""}.`);
    }
    console.log(JSON.stringify({ ok: true, action: "wait", selector: flags.selector, enabled: wantEnabled }));
    return;
  }
  await new Promise((r) => setTimeout(r, ms));
  console.log(JSON.stringify({ ok: true, action: "wait", ms }));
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
  if (!flags.out) throw new Error("--out <path> is required (e.g. --out build/verify-guccibot/$RUN_ID/after.png).");
  const outPath = resolve(flags.out);
  const { data } = await withCdp(session, (send) => send("Page.captureScreenshot", { format: "png" }));
  mkdirSync(dirname(outPath), { recursive: true });
  const buf = Buffer.from(data, "base64");
  writeFileSync(outPath, buf);
  console.log(JSON.stringify({ ok: true, action: "screenshot", out: outPath, bytes: buf.length }));
}

async function cmdFrames(flags) {
  const session = loadSession(flags["run-id"]);
  if (!flags["out-dir"]) throw new Error("--out-dir <dir> is required.");
  const outDir = resolve(flags["out-dir"]);
  const count = Math.min(30, Math.max(1, Number(flags.count || 5)));
  const intervalMs = Math.max(50, Number(flags["interval-ms"] || 150));
  mkdirSync(outDir, { recursive: true });
  const files = [];
  await withCdp(session, async (send) => {
    for (let i = 1; i <= count; i++) {
      const { data } = await send("Page.captureScreenshot", { format: "png" });
      const file = join(outDir, `frame-${String(i).padStart(2, "0")}.png`);
      writeFileSync(file, Buffer.from(data, "base64"));
      files.push(file);
      if (i < count) await new Promise((r) => setTimeout(r, intervalMs));
    }
  });
  console.log(JSON.stringify({ ok: true, action: "frames", count: files.length, outDir, files }));
}

async function cmdTrace(flags) {
  const session = loadSession(flags["run-id"]);
  if (!flags.out) throw new Error("--out <path> is required (e.g. --out build/verify-guccibot/$RUN_ID/trace.json).");
  const outPath = resolve(flags.out);
  const durationMs = Math.max(200, Number(flags["duration-ms"] || 800));
  const result = await withCdp(session, async (send, _page, on) => {
    await send("Performance.enable");
    const chunks = [];
    let resolveComplete;
    const done = new Promise((ok) => { resolveComplete = ok; });
    on("Tracing.dataCollected", (params) => {
      if (Array.isArray(params?.value)) chunks.push(...params.value);
    });
    on("Tracing.tracingComplete", () => resolveComplete());
    await send("Tracing.start", {
      categories: "devtools.timeline,disabled-by-default-devtools.timeline,v8.execute,blink.user_timing",
      transferMode: "ReportEvents",
    });
    await new Promise((r) => setTimeout(r, durationMs));
    await send("Tracing.end");
    await Promise.race([done, new Promise((r) => setTimeout(r, 5000))]);
    const { metrics } = await send("Performance.getMetrics");
    const summary = Object.fromEntries(metrics.map((m) => [m.name, m.value]));
    return {
      runId: session.runId,
      scenario: session.scenario,
      gitSha: session.gitSha,
      durationMs,
      metrics: {
        Nodes: summary.Nodes,
        LayoutCount: summary.LayoutCount,
        LayoutDuration: summary.LayoutDuration,
        RecalcStyleCount: summary.RecalcStyleCount,
        ScriptDuration: summary.ScriptDuration,
        TaskDuration: summary.TaskDuration,
        JSHeapUsedSize: summary.JSHeapUsedSize,
      },
      traceEventCount: chunks.length,
      traceEvents: chunks,
    };
  });
  mkdirSync(dirname(outPath), { recursive: true });
  writeFileSync(outPath, JSON.stringify(result, null, 2));
  console.log(JSON.stringify({
    ok: true,
    action: "trace",
    out: outPath,
    traceEventCount: result.traceEventCount,
    metrics: result.metrics,
  }, null, 2));
}

const mailSummary = (it) => it && { account: it.account, access: it.access, watches: it.watches, withheld: it.withheld };

async function cmdState(flags) {
  const session = loadSession(flags["run-id"]);
  if (session.mode === "native") {
    const view = await nativeFetch(session, "/view");
    const summary = {
      mode: "native",
      runId: session.runId,
      currentBot: view.bots?.find((b) => b.id === view.current)?.name,
      runner: view.agents?.runner,
      theme: view.theme,
      phase: view.phase,
      isHandsFree: view.isHandsFree,
      isMuted: view.isMuted,
      messageCount: view.lines?.length ?? 0,
      botCount: view.bots?.length ?? 0,
    };
    if (flags.out) {
      const outPath = resolve(flags.out);
      mkdirSync(dirname(outPath), { recursive: true });
      writeFileSync(outPath, JSON.stringify({ summary, view }, null, 2) + "\n");
      console.log(JSON.stringify({ ok: true, mode: "native", action: "state", out: outPath }));
    } else {
      console.log(JSON.stringify(summary, null, 2));
    }
    return;
  }
  const statePath = join(session.runDir, "state.json");
  const actionsPath = join(session.runDir, "actions.ndjson");
  const state = JSON.parse(readFileSync(statePath, "utf8"));
  const actions = existsSync(actionsPath)
    ? readFileSync(actionsPath, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l))
    : [];
  const summary = {
    runId: session.runId,
    scenario: session.scenario,
    page: session.page,
    currentBot: state.view.bots.find((b) => b.id === state.view.current)?.name,
    runner: state.view.agents?.runner,
    isHandsFree: state.view.isHandsFree,
    isMuted: state.view.isMuted,
    pendingApprovals: state.view.agents?.approvals?.length ?? 0,
    pendingNotion: !!state.view.notion,
    mailCards: (state.view.mail?.cards ?? []).map((c) => ({ id: c.id, service: c.service, is: c.note.is, stage: c.note.stage?.is ?? null })),
    messageCount: state.view.lines?.length ?? 0,
    lastMessages: (state.view.lines ?? []).slice(-4).map((l) => ({ kind: l.kind.type, text: l.text })),
    historyByBot: Object.fromEntries(state.view.bots.map((b) => [b.id, { thread: b.thread, autoChats: b.autoChats, archivedChats: b.archivedChats }])),
    rulesByBot: Object.fromEntries(state.view.bots.map((b) => [b.name, b.rules.map((r) => ({ text: r.text, isOn: r.isOn, kind: r.kind }))])),
    roundsByBot: Object.fromEntries(state.view.bots.map((b) => [b.name, (b.rounds ?? []).map((r) => ({
      name: r.name, paused: r.paused, minutes: r.minutes, schedule: r.schedule, next: r.next, runIn: r.runIn ?? "chat",
    }))])),
    t3Code: state.view.isConnected ? "connected" : state.view.isConnecting ? "connecting" : state.view.connectionProblem ?? "off",
    gmail: mailSummary(state.view.mail?.gmail),
    outlook: mailSummary(state.view.mail?.outlook),
    notionByBot: Object.fromEntries(state.view.bots.map((b) => [b.name, state.notion?.[b.id]?.access ?? "off"])),
    elevenlabs: state.elevenlabs,
    connectUrl: state.view.connectUrl ?? null,
    environments: (state.view.environments ?? []).map((e) => ({ id: e.id, name: e.name, online: e.online, latencyMs: e.latencyMs, trouble: e.trouble ?? null })),
    homeByBot: Object.fromEntries(state.view.bots.map((b) => [b.name, b.home ?? null])),
    secretNames: Object.keys(state.secrets).sort(),
    grantsByBot: state.grantsByBot,
    linksByBot: state.linksByBot,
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

async function cmdAct(flags) {
  const session = loadSession(flags["run-id"]);
  if (!flags.json) throw new Error('--json \'<Act JSON>\' is required, e.g. --json \'{"do":"chooseTheme","theme":"light"}\'.');
  const payload = JSON.parse(flags.json);
  if (session.mode === "native") {
    await nativeFetch(session, "/act", { method: "POST", body: JSON.stringify(payload) });
    console.log(JSON.stringify({ ok: true, mode: "native", action: "act", do: payload.do }));
    return;
  }
  const res = await fetch(`http://127.0.0.1:${session.httpPort}/__invoke`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ command: "act", args: { act: payload } }),
  });
  if (!res.ok) throw new Error(`Bridge act failed: ${await res.text()}`);
  console.log(JSON.stringify({ ok: true, mode: "chromium", action: "act", do: payload.do }));
}

async function cmdHome(flags) {
  const session = loadSession(flags["run-id"]), known = ["connected", "connecting", "offline", "refused", "fails", "arrive", "knock", "offer"];
  if (!known.includes(flags.is)) throw new Error(`--is has to be one of: ${known.join(", ")}.`);
  const asked = new URLSearchParams(Object.entries(flags).filter(([name]) => ["is", "why", "fix", "link"].includes(name)));
  const res = await fetch(`http://127.0.0.1:${session.httpPort}/__home?${asked}`, { method: "POST" });
  if (!res.ok) throw new Error("The bots live on this computer, so it can't get out of reach. Next step: launch with `--scenario elsewhere`.");
  console.log(JSON.stringify({ ok: true, action: "home", is: flags.is }));
}

async function cmdNext(flags) {
  const session = loadSession(flags["run-id"]);
  const ways = ["fail", "decline", "refuse", "hold", "close", "work"];
  if (!ways.includes(flags.ends)) throw new Error(`--ends takes one of ${ways.join(", ")}.`);
  await fetch(`http://127.0.0.1:${session.httpPort}/__next?ends=${flags.ends}`, { method: "POST" });
  console.log(JSON.stringify({ ok: true, action: "next", ends: flags.ends }));
}

/** The browser's helpers that outlived it on Windows, where they keep the profile locked. Their command line names the run
 * dir, so they're never the user's own. */
function strandedHelpers(runDir) {
  if (process.platform !== "win32") return [];
  const list = `Get-CimInstance Win32_Process -Filter "name='msedge.exe' or name='chrome.exe'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains('${runDir}${sep}') } | ForEach-Object { $_.ProcessId }`;
  try {
    return execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", list], { encoding: "utf8" }).split(/\s+/).filter(Boolean).map(Number);
  } catch {
    return [];
  }
}

async function cmdCleanup(flags) {
  const runId = flags["run-id"];
  if (!runId) throw new Error("--run-id is required. Example: `control-guccibot.mjs cleanup --run-id verify-1`.");
  const dryRun = !!flags["dry-run"];
  const runDir = runDirFor(runId);
  const sessionPath = join(runDir, "session.json");
  const targets = [];
  let nativeSession = null, session = null;
  if (existsSync(sessionPath)) {
    session = JSON.parse(readFileSync(sessionPath, "utf8"));
    if (session.mode === "native") {
      nativeSession = session;
      if (pidAlive(session.nativePid)) targets.push({ label: "native", pid: session.nativePid });
    } else {
      for (const [label, pid] of [["chrome", session.chromePid], ["server", session.serverPid]]) {
        if (pidAlive(pid)) targets.push({ label, pid });
      }
    }
  }
  if (dryRun) {
    console.log(JSON.stringify({
      ok: true,
      action: "cleanup",
      dryRun: true,
      runId,
      wouldKill: targets,
      wouldRemoveRunDir: existsSync(runDir) ? runDir : null,
      preservedEvidenceDir: evidenceDirFor(runId),
    }, null, 2));
    return;
  }
  if (nativeSession && pidAlive(nativeSession.nativePid)) {
    try { await nativeFetch(nativeSession, "/quit", { method: "POST" }); } catch {}
  }
  // Closing it takes its helpers along, which on Windows would live on and keep the profile locked.
  if (session && targets.some((t) => t.label === "chrome")) {
    try { await withCdp(session, (send) => Promise.race([send("Browser.close"), new Promise((r) => setTimeout(r, 1000))])); } catch {}
    const closing = Date.now() + 5000;
    while (pidAlive(session.chromePid) && Date.now() < closing) await new Promise((r) => setTimeout(r, 50));
  }
  const killed = [];
  for (const t of targets) {
    if (!pidAlive(t.pid)) {
      killed.push(t);
      continue;
    }
    try {
      process.kill(t.pid, "SIGTERM");
      killed.push(t);
    } catch {}
  }
  const deadline = Date.now() + 2000;
  while (Date.now() < deadline && killed.some((t) => pidAlive(t.pid))) {
    await new Promise((r) => setTimeout(r, 50));
  }
  for (const t of killed) {
    if (pidAlive(t.pid)) {
      try { process.kill(t.pid, "SIGKILL"); } catch {}
    }
  }
  for (const pid of strandedHelpers(runDir)) {
    try { process.kill(pid, "SIGKILL"); } catch {}
  }
  if (existsSync(runDir)) {
    // The last helper can still hold a file for a moment.
    for (let tries = 0; ; tries++) {
      try {
        rmSync(runDir, { recursive: true, force: true });
        break;
      } catch (error) {
        if (tries >= 40) throw error;
        await new Promise((r) => setTimeout(r, 250));
      }
    }
  }
  console.log(JSON.stringify({
    ok: true,
    action: "cleanup",
    dryRun: false,
    runId,
    killed,
    removedRunDir: runDir,
    preservedEvidenceDir: evidenceDirFor(runId),
  }, null, 2));
}

// ---------- Dispatch ----------

const { cmd, flags } = parseArgs(process.argv.slice(2));
if (!cmd || cmd === "help" || cmd === "--help" || cmd === "-h") {
  console.log(HELP._root);
  process.exit(0);
}
if (flags.help && HELP[cmd]) {
  console.log(HELP[cmd]);
  process.exit(0);
}

withWebSocket();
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
    case "wait": await cmdWait(flags); break;
    case "aria": await cmdAria(flags); break;
    case "screenshot": await cmdScreenshot(flags); break;
    case "frames": await cmdFrames(flags); break;
    case "trace": await cmdTrace(flags); break;
    case "state": await cmdState(flags); break;
    case "act": await cmdAct(flags); break;
    case "next": await cmdNext(flags); break;
    case "home": await cmdHome(flags); break;
    case "scenarios": console.log(JSON.stringify(SCENARIOS, null, 2)); break;
    case "cleanup": await cmdCleanup(flags); break;
    default:
      console.error(`Unknown subcommand "${cmd}". Run \`control-guccibot.mjs --help\` to see available subcommands.`);
      process.exit(2);
  }
} catch (err) {
  console.error(err.message || String(err));
  process.exit(1);
}
