// Picking a bot in the sidebar or the bot menu shows its chat, whatever was open over the last one.
// Runs the real pages in a headless Chrome or Edge, as in `look.sh` but without the app: `node --test app/look/switch.test.mjs`.
// Set CHROME to the browser's path if it isn't found.
import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const ui = fileURLToPath(new URL("../ui/", import.meta.url));
const view = JSON.parse(readFileSync(new URL("two-bots.json", import.meta.url)));
const types = { ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml" };

const browser = [
  process.env.CHROME,
  "/usr/bin/google-chrome",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
].find((path) => path && existsSync(path));

/** Runs in the page: does `steps` one after another, each once its selector is there, and writes down what it saw. */
function drive(steps, activity) {
  const wait = (selector) => new Promise((done, fail) => {
    const started = Date.now();
    const look = () => document.querySelector(selector) ? done(document.querySelector(selector))
      : Date.now() - started > 2000 ? fail(new Error(`No ${selector}`)) : setTimeout(look, 20);
    look();
  });
  const settle = () => new Promise((done) => setTimeout(done, 100));
  (async () => {
    if (window.demo.name === "history") {
      const actions = [];
      console.log = (name, args) => actions.push({ name, ...args });
      const click = async (selector) => (await wait(selector)).click();
      const open = () => click('button[aria-label="Chat History"]');
      await open();
      const toggle = await wait('.history [role="switch"]');
      const initiallyOn = toggle.checked;
      toggle.click();
      await click(".history .danger");
      const cancel = await wait(".delete-history button[autofocus]");
      const safeFocus = document.activeElement === cancel;
      cancel.click();
      await open();
      await click(".history .danger");
      const picker = await wait('.delete-history select');
      picker.value = "older";
      picker.dispatchEvent(new Event("change", { bubbles: true }));
      await settle();
      const confirmation = document.querySelector(".delete-history p").innerText;
      await click(".delete-history .danger");
      await open();
      await click('button[aria-label="New Chat"]');
      return { actions: actions.filter((action) => action.name !== "show_sidebar"), initiallyOn, safeFocus, confirmation };
    }
    if (window.demo.name === "environments") {
      const actions = [];
      console.log = (name, data) => actions.push({ name, data });
      const section = await wait("section.environments");
      const text = section.innerText;
      const pane = document.querySelector(".settings .scroll");
      const overflow = pane.scrollWidth > pane.clientWidth;
      // Trigger pairing code creation and dismissal.
      const pairBtn = [...section.querySelectorAll("button")].find((b) => b.textContent.trim() === "Pair this machine");
      pairBtn.click();
      await settle();
      const dismissBtn = [...section.querySelectorAll("button")].find((b) => b.textContent.trim() === "Dismiss");
      dismissBtn.click();
      await settle();
      // Unlink first linked machine.
      const unlinkBtn = section.querySelector(".env-row .link.danger");
      unlinkBtn.click();
      await settle();
      // Open Link machine form and submit pairing code.
      const linkToggle = [...section.querySelectorAll("button")].find((b) => b.textContent.trim() === "Link machine");
      linkToggle.click();
      await settle();
      const codeInput = await wait('.env-link-form input[name="code"]');
      codeInput.value = "654321";
      codeInput.dispatchEvent(new Event("input", { bubbles: true }));
      await settle();
      section.querySelector(".env-link-form .primary").click();
      await settle();
      // Reopen Link machine form, switch to Direct URL, and submit.
      [...section.querySelectorAll("button")].find((b) => b.textContent.trim() === "Link machine").click();
      await settle();
      const directRadio = await wait('.env-link-form input[value="direct"]');
      directRadio.click();
      await settle();
      for (const [field, val] of [["name", "Workstation"], ["url", "http://127.0.0.1:4242"], ["secret", "top-secret"]]) {
        const input = await wait(`.env-link-form input[name="${field}"]`);
        input.value = val;
        input.dispatchEvent(new Event("input", { bubbles: true }));
      }
      await settle();
      section.querySelector(".env-link-form .primary").click();
      await settle();
      // Switch to Bot Profile and change Home environment.
      document.querySelector('.settings [aria-label="Settings"] label:nth-child(2)').click();
      const homeSelect = await wait('select[aria-label="Home environment"]');
      const homeOptions = [...homeSelect.options].map((o) => o.textContent);
      homeSelect.value = "mac-studio";
      homeSelect.dispatchEvent(new Event("change", { bubbles: true }));
      await settle();
      homeSelect.value = "";
      homeSelect.dispatchEvent(new Event("change", { bubbles: true }));
      await settle();
      return { text, overflow, homeOptions, actions: actions.filter((a) => a.name !== "show_sidebar") };
    }
    if (window.demo.name === "skills") {
      const actions = [];
      console.log = (name) => actions.push(name);
      const field = await wait('textarea[aria-label="Message"]');
      field.focus();
      const type = (text) => document.execCommand("insertText", false, text);
      const press = (key) => !field.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
      const selected = () => document.getElementById(field.getAttribute("aria-activedescendant"))?.querySelector("strong").textContent;
      const options = () => [...document.querySelectorAll("#skills strong")].map((row) => row.textContent);
      if (steps[0] === "weekly") {
        type("Every Sunday, run /pot");
        await wait('#skills [aria-selected="true"]');
        press("Tab");
        type("on ");
        type("@");
        const project = await wait('[aria-label="Projects"] [aria-selected="true"]');
        press("Enter");
        return { project: project.innerText, text: field.value, sent: actions.includes("submit") };
      }
      if (steps[0] === "rank") {
        window.demo.skills = ["catz", "c-a-t", "ctat", "xycat", "a-cat", "caty", "cat"].map((name) => ({ name, description: "" }));
        window.demo.skills.push({ name: "literal", description: "Cat" }, { name: "unrelated", description: "Check a task" });
        type("/CAT");
        await wait('#skills [aria-selected="true"]');
        const ranked = options();
        const dismissed = press("Escape");
        await settle();
        const closed = dismissed && !document.querySelector("#skills") && field.value === "/CAT";
        field.click();
        await wait('#skills [aria-selected="true"]');
        press("ArrowUp");
        await settle();
        const last = selected();
        press("ArrowDown");
        await settle();
        const first = selected();
        press("ArrowDown");
        await settle();
        const accepted = press("Enter");
        await settle();
        const command = field.value;
        document.execCommand("undo");
        await settle();
        return { ranked, last, first, accepted, command, restored: field.value, closed, sent: actions.includes("submit") };
      }
      type("/pot");
      await wait('#skills [aria-selected="true"]');
      if (steps[0] === "refresh") {
        const original = window.demo.skills[0];
        const added = { name: "potion", description: "Mix ingredients" };
        window.demo.skills = [original, added];
        await wait('#skills [title="Mix ingredients"]');
        const afterAdd = { rows: options(), selected: selected() };
        window.demo.skills = [added];
        await wait('#skills button:only-child[title="Mix ingredients"]');
        const afterRemove = selected();
        window.demo.skills = [];
        await wait("#skills [role=status]");
        window.demo.skills = [{ ...original, description: "New instructions" }];
        await wait('#skills [title="New instructions"]');
        press("Enter");
        await settle();
        type("check this");
        await wait(".skill-chip");
        window.demo.skills = [];
        await wait(".mirror:not(:has(.skill-chip))");
        return { afterAdd, afterRemove, command: field.value, sent: actions.includes("submit") };
      }
      const accepted = press("Tab");
      await settle();
      type("check this");
      await settle();
      const label = () => field.parentElement.innerText.includes("Poteto Mode");
      const picked = { accepted, command: field.value, chip: label(), sent: actions.includes("submit") };
      field.select();
      type("/poteto-mode");
      await settle();
      const typed = label();
      press("Enter");
      return { picked, typed, sent: actions.includes("submit") };
    }
    if (window.demo.name === "permissions") {
      const actions = [];
      console.log = (name, data) => actions.push({ name, data });
      const choose = async (control, value) => {
        control.value = value;
        control.dispatchEvent(new Event("change", { bubbles: true }));
        await settle();
      };
      if (window.demo.open === "settings") {
        const select = await wait('select[aria-label="Commands and actions"]');
        await choose(select, "fullAccess");
        return { options: [...select.options].map((o) => o.textContent), action: actions.find((a) => a.name === "chooseComputer") };
      }
      if (window.demo.open === "rules") {
        const select = await wait(".bot-access select");
        await choose(select, "alwaysAllow");
        await choose(select, "");
        return { actions: actions.filter((a) => a.name === "chooseBotComputer"), history: document.querySelector('[aria-label="Round history"]').innerText };
      }
      if (window.demo.open === "roundAdd") {
        for (const [selector, value] of [[".round-field input", "Find news"], ["#round-task", "/nyhetskollen"]]) {
          const field = await wait(selector);
          field.value = value;
          field.dispatchEvent(new Event("input", { bubbles: true }));
          await settle();
        }
        const button = document.querySelector(".round-actions .default");
        const hasAdvanced = !!document.querySelector(".round-advanced");
        button.click();
        const saved = actions.find((a) => a.name === "saveRound")?.data;
        return { label: button.textContent, task: saved?.source.task, consent: saved?.consent, runIn: saved?.runIn, access: saved?.access, hasAdvanced };
      }
      if (window.demo.open === "rounds") {
        const panel = await wait(".run-history");
        const rows = [...panel.querySelectorAll("details")];
        const initial = rows.map((row) => row.open);
        rows[0].querySelector("button").click();
        rows[1].querySelector("summary").click();
        await settle();
        return { initial, text: panel.innerText };
      }
      const toggle = await wait(".round-toggle input");
      const cadence = document.querySelector(".round-interval small").innerText;
      const sheet = document.querySelector("dialog");
      const overflow = sheet.scrollWidth > sheet.clientWidth;
      toggle.click();
      await settle();
      document.querySelector(".round-actions .default").click();
      const saved = actions.find((a) => a.name === "saveRound")?.data;
      return { cadence, overflow, consent: saved?.consent, runIn: saved?.runIn, vault: saved?.vault?.id ?? null, access: saved?.access };
    }
    if (activity) {
      await wait("nav .bot");
      return [...document.querySelectorAll("nav .bot")].map((row) => ({
        label: row.querySelector(".bot-activity")?.innerText ?? "",
        tag: row.querySelector(".bot-tag")?.innerText ?? "",
        moving: row.querySelector(".face").getAnimations({ subtree: true }).length > 0,
      }));
    }
    if (window.demo.name === "vault-existing") await wait(".feeds .destination + button");
    for (const selector of steps) {
      (await wait(selector)).click();
      await settle();
    }
    if (window.demo.name === "running-rounds") {
      const log = await wait('[role="log"]');
      return {
        rows: [...log.querySelectorAll('[role="status"]')].map((row) => row.innerText.trim()),
        moving: [...document.querySelectorAll(".picker .face, [role=log] .face")].map((face) => !!face.getAnimations().length),
        steps: [...log.querySelectorAll(".tool-activity li")].map((step) => step.innerText.replace(/\s+/g, " ")),
      };
    }
    if (window.demo.name === "live") {
      const row = document.querySelector(".working");
      return {
        label: row?.innerText.trim(),
        sidebar: document.querySelector("nav .bot-activity")?.innerText.trim(),
        moving: !!row?.querySelector(".face").getAnimations().length,
        sweep: !!row?.lastElementChild.getAnimations().length,
        icon: row?.querySelector("img")?.getAttribute("src"),
        chatAnimationsOutsideRow: document.getAnimations().filter((animation) =>
          animation.animationName?.startsWith("chat-") && !row?.contains(animation.effect.target)).length,
        steps: [...document.querySelectorAll(".tool-activity li span")].map((step) => step.textContent),
        controls: [...document.querySelectorAll(".controls button")].map((b) => b.textContent.trim() || b.ariaLabel)
          .filter((name) => ["Queue", "Send now", "Stop"].includes(name)),
      };
    }
    if (window.demo.name === "vault-link") {
      return {
        label: document.querySelector(".vault-linked span, .vault-secret .primary")?.textContent.trim(),
        linked: window.demo.links?.[window.demo.view.current] ?? [],
        requests: !!document.querySelector(".feeds"),
      };
    }
    if (window.demo.name === "vault-existing") {
      return {
        canAdd: !!document.querySelector(".feeds .primary, .feeds form"),
        canRevoke: !!document.querySelector(".feeds .destination + button"),
      };
    }
    if (window.demo.name === "vault-grant") {
      return {
        review: document.querySelector(".grant-review h3")?.textContent,
        approved: window.demo.grants.map(({ url }) => url),
      };
    }
    if (window.demo.open === "profile") {
      return document.querySelector("#settings-apps").parentElement.innerText;
    }
    if (window.demo.open === "roundAdd") {
      return (await wait(".round-editor")).innerText;
    }
    const settings = document.querySelector(".settings");
    if (settings) {
      const tabs = [...settings.querySelectorAll('[aria-label="Settings"] label')];
      const wrapped = tabs.filter((tab) => {
        const range = document.createRange();
        range.selectNodeContents(tab.querySelector("span").lastChild);
        return range.getClientRects().length !== 1;
      });
      const pane = settings.querySelector(".scroll");
      return {
        runner: settings.querySelector('select[aria-label="Run bots with"]')?.selectedOptions[0]?.textContent,
        selected: tabs.find((tab) => tab.querySelector(":checked")).textContent.trim(),
        wrapped: wrapped.map((tab) => tab.textContent.trim()),
        overflow: pane.scrollWidth > pane.clientWidth,
        headings: [...pane.querySelectorAll("h3")].map((it) => it.textContent.trim()),
      };
    }
    const shown = ["section.rules", "section.rounds", ".settings", ".bot-menu"].filter((it) => document.querySelector(it));
    return { shown, chat: !document.querySelector(".conversation").inert };
  })().then((result) => result, (error) => ({ error: error.message }))
    .then((result) => document.body.append(Object.assign(document.createElement("output"), { id: "result", textContent: JSON.stringify(result) })));
}

let server, address;
before(async () => {
  server = createServer((request, response) => {
    const url = new URL(request.url, "http://here");
    if (url.pathname === "/test.html") {
      const { open, steps, activity, runner } = JSON.parse(url.searchParams.get("case"));
      const demo = open === "vault" ? { name: "vault-grant", vault: ["GITHUB_TOKEN"], grants: [] } : {};
      if (open === "vault-link" || open === "vault-existing") {
        Object.assign(demo, { name: open, open: "vault", vault: ["NEWS_BOT_TOKEN"], grants: [], view: structuredClone(view) });
        demo.view.agents.runner = "codex";
        demo.view.agents.computer = "fullAccess";
        if (open === "vault-existing") {
          demo.grants.push({ id: "feed", name: "NEWS_BOT_TOKEN", auth: "bearer", url: "https://example.com/feed" });
        }
      }
      if (open === "history") {
        demo.name = open;
        demo.view = structuredClone(view);
        const bot = demo.view.bots.find((bot) => bot.id === view.current);
        bot.thread = "current";
        bot.archivedChats = [{ thread: "older", title: "Dashboard review" }];
      }
      if (open === "environments") {
        demo.name = open;
        demo.open = "settings";
        demo.view = structuredClone(view);
        demo.view.environments = [
          { id: "mac-studio", name: "Mac Studio", url: "http://127.0.0.1:4242", runners: ["claude", "codex"], online: true, lastSeen: 1700000000, latencyMs: 14 },
          { id: "linux-box", name: "Linux Box", url: "http://10.0.0.5:4242", runners: ["t3Code"], online: false, lastSeen: 1700000000 },
        ];
        demo.view.pairing = { code: "482913", expiresAt: 1797685320 };
      }
      if (open === "skills") {
        demo.name = "skills";
        demo.view = { ...view, localProjects: ["GucciBot", "My project"] };
        demo.open = null;
        demo.skills = [{ name: "poteto-mode", description: "Review a change" }];
      }
      if (open?.permissions) {
        demo.name = "permissions";
        demo.open = open.permissions;
        demo.view = structuredClone(view);
        demo.view.agents.runner = "codex";
        demo.view.roundHistory = [{ when: "2026-03-26T14:00:00Z", task: "Check disk", result: "Space available" }];
        const bot = demo.view.bots.find((bot) => bot.id === view.current);
        bot.rounds = [{ id: "sample", name: "Check disk", source: { task: "Check disk space" }, runner: "Codex",
          next: 10000, minutes: 10080, weekday: "Sunday", access: { computer: "neverAllow", folder: null, skipApproval: false, publish: false } }];
        if (steps?.[0] === "changedRunner") {
          demo.view.agents.runner = "claude";
          Object.assign(bot.rounds[0].access, { mode: "project", webSearch: true, folder: process.platform === "win32" ? "C:/work" : "/work", allowSubagents: true });
        }
        if (steps?.[0] === "project") bot.rounds[0].source.task = "/maintain-verification-skill";
        if (open.permissions === "rounds") {
          bot.rounds[0].history = [
            { started: 3000, finished: 4000, outcome: "blocked", report: "Stopped early", diagnostics: ["Missing folder"],
              steps: [{ run: "x", id: "1", tool: "read", status: "failed" }] },
            { started: 1000, finished: 2000, outcome: "partial", report: "Checked files", checkpoint: "Next file", steps: [], diagnostics: [] },
          ];
        }
        if (open.request) {
          demo.grants = [{ id: "feed", name: "NEWS_BOT_TOKEN", auth: "bearer", url: "https://example.com/feed" }];
          bot.rounds[0].vault = demo.grants[0];
          demo.disableRequest = open.request === "disable";
        }
      }
      if (open === "running-rounds") {
        const bots = structuredClone(view.bots);
        bots[0].rounds = [{ id: "other", name: "Other bot" }];
        bots[1].activity = "round";
        bots[1].rounds = [{ id: "news", name: "Morning news" }, { id: "disk", name: "Check disk" }, { id: "idle", name: "Idle" }];
        demo.name = open;
        demo.view = { ...view, bots, current: bots[1].id, lines: [], runningRounds: ["other", "disk", "news"],
          roundActivity: {
            other: [{ run: "x", id: "1", tool: "edit", status: "running" }],
            disk: [{ run: "r", id: "1", tool: "read", status: "succeeded" }, { run: "r", id: "2", tool: "command", status: "running" }],
          } };
      }
      if (open?.live) {
        demo.name = "live";
        demo.view = structuredClone(view);
        const live = demo.view;
        if (open.custom) {
          live.current = live.bots[1].id;
          live.bots.forEach((bot, index) => { bot.icon = index + 1; });
        }
        live.bots.find((bot) => bot.id === live.current).activity = open.live;
        live.phase.is = "thinking";
        live.currentStep = "Editing files";
        live.canSteer = open.canSteer;
        live.draft.text = "Check the tests";
        live.lines.push({ id: 8, kind: { type: "activity", name: [
          { run: "r", id: "1", tool: "command", status: "failed" },
          { run: "r", id: "2", tool: "edit", status: "running" },
        ] } });
      }
      if (open === "vault" || open?.team) {
        demo.view ??= structuredClone(view);
        demo.view.groups.push({ id: "team", name: "News", isTeam: true });
        for (const bot of demo.view.bots) bot.group = "team";
      }
      if (runner) demo.view = { ...view, agents: { ...view.agents, runner } };
      if (activity) {
        const bots = activity.map((state, i) => ({ ...view.bots[0], id: String(i), activity: state }));
        bots[1].tag = "Chief of staff";
        demo.view = { ...view, bots, current: bots[0].id };
      }
      response.setHeader("content-type", "text/html");
      return response.end(`<!doctype html><html lang="en"><meta charset="utf-8">
        <script>window.demo = ${JSON.stringify({ view, open: open?.live ? null : open, ...demo })}</script>
        <link rel="stylesheet" href="style.css"><script type="module" src="main.js"></script>
        <script type="module">(${drive})(${JSON.stringify(steps)}, ${!!activity})</script>`);
    }
    const file = join(ui, url.pathname);
    if (!file.startsWith(ui) || !existsSync(file)) return response.writeHead(404).end();
    response.setHeader("content-type", types[extname(file)] ?? "application/octet-stream");
    response.end(readFileSync(file));
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  address = `http://127.0.0.1:${server.address().port}`;
});
after(() => server.close());

/** Opens the window with `open` showing, clicks each of `steps` in turn and says what shows then. */
async function run({ open = null, steps, width = 900, activity, runner, reduced = false }) {
  const url = `${address}/test.html?case=${encodeURIComponent(JSON.stringify({ open, steps, activity, runner }))}`;
  // A profile of its own, or a browser that's already open would take the page and this one would quit at once.
  const profile = mkdtempSync(join(tmpdir(), "guccibot-pages-"));
  const { stdout, stderr } = await new Promise((done) => execFile(browser, ["--headless=new", "--disable-gpu",
    "--no-first-run", "--no-sandbox", `--user-data-dir=${profile}`, `--window-size=${width},700`,
    ...(reduced ? ["--force-prefers-reduced-motion"] : []),
    "--virtual-time-budget=8000", "--dump-dom", url], { timeout: 60000 }, (_, stdout, stderr) => done({ stdout, stderr })));
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  const found = /<output id="result">(.*?)<\/output>/s.exec(stdout);
  assert.ok(found, `The page didn't finish:\n${stderr}`);
  const result = JSON.parse(found[1]);
  assert.equal(result.error, undefined);
  return result;
}

const other = "nav button.bot:not([aria-current])";
const chat = { shown: [], chat: true };
// Only skipped away from CI, where a missing browser fails instead.
const skip = !browser && !process.env.CI && "no Chrome or Edge; set CHROME";

test("weekly requests complete the skill and project without submitting", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["weekly"] }), {
    project: "GucciBot", text: "Every Sunday, run /poteto-mode on @GucciBot ", sent: false,
  });
});

test("Tab completes a chat skill and typed commands show the same chip", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: [] }), {
    picked: { accepted: true, command: "/poteto-mode check this", chip: true, sent: false },
    typed: true, sent: true,
  });
});

test("slash search ranks matches, wraps, completes with Enter, and supports Undo and Escape", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["rank"] }), {
    ranked: ["/cat", "/caty", "/catz", "/a-cat", "/xycat", "/literal", "/ctat", "/c-a-t"],
    last: "/c-a-t", first: "/cat", accepted: true, command: "/caty ", restored: "/CAT", closed: true, sent: false,
  });
});

test("an open slash menu follows skill changes and keeps the highlighted name until removed", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["refresh"] }), {
    afterAdd: { rows: ["/potion", "/poteto-mode"], selected: "/poteto-mode" },
    afterRemove: "/potion", command: "/poteto-mode check this", sent: false,
  });
});

test("idle bots stay still and reduced motion keeps every activity label", { skip }, async () => {
  const activity = [null, "working", "typing", "round", "waiting", "speaking"];
  for (const reduced of [false, true]) {
    const rows = await run({ activity, reduced });
    assert.deepEqual(rows.map((row) => row.tag), ["", "Chief of staff", "", "", "", ""]);
    assert.deepEqual(rows.map((row) => row.label), ["", "Working", "Typing", "Running Round", "Needs you", "Speaking"]);
    assert.deepEqual(rows.map((row) => row.moving), activity.map((state) => !!state && !reduced));
  }
});

test("the sidebar shows the picked bot's chat over Rules", { skip }, async () => {
  assert.deepEqual(await run({ open: "rules", steps: [other] }), chat);
});

test("the sidebar shows the picked bot's chat over Rounds", { skip }, async () => {
  assert.deepEqual(await run({ open: "rounds", steps: [other] }), chat);
});

test("the sidebar shows the picked bot's chat over Settings opened from Rules", { skip }, async () => {
  assert.deepEqual(await run({ open: "rules", steps: ['nav button[aria-label="Settings"]', other] }), chat);
});

test("the bot menu of a narrow window shows the picked bot's chat over Rules", { skip }, async () => {
  assert.deepEqual(await run({ open: "rules", steps: ["button.picker", ".bot-menu button:not([aria-current]):not(.new)"], width: 500 }), chat);
});

test("Rules and Rounds still open from their buttons", { skip }, async () => {
  assert.deepEqual(await run({ steps: ['button.rules-button[aria-controls="rules"]'] }), { shown: ["section.rules"], chat: false });
  assert.deepEqual(await run({ steps: ['button.rules-button[aria-controls="rounds"]'] }), { shown: ["section.rounds"], chat: false });
});

for (const width of [400, 640, 1180]) {
  test(`Settings at ${width}px keeps tab names on one line and opens each page`, { skip }, async () => {
    const steps = [];
    for (const [index, name, heading] of [[2, "Bot Profile", "Identity"], [3, "Vault", "Secrets"], [1, "General", "Voice input"]]) {
      steps.push(`.settings [aria-label="Settings"] label:nth-child(${index})`);
      const result = await run({ open: "settings", steps, width });
      assert.equal(result.selected, name);
      assert.deepEqual(result.wrapped, []);
      assert.equal(result.overflow, false);
      assert.ok(result.headings.includes(heading));
    }
  });
}

test("linking a saved secret to a bot takes one click and no URL", { skip }, async () => {
  const steps = [".vault-secret .primary"];
  const inspect = () => run({ open: "vault-link", steps, width: 400 });
  assert.deepEqual(await inspect(), { label: "Linked to Potato", linked: ["NEWS_BOT_TOKEN"], requests: false });
  steps.push(".vault-linked button");
  assert.deepEqual(await inspect(), { label: "Link to Potato", linked: [], requests: false });
});

test("a private bot can revoke a previous request without seeing the URL setup form", { skip }, async () => {
  const inspect = (steps) => run({ open: "vault-existing", steps });
  assert.deepEqual(await inspect([]), { canAdd: false, canRevoke: true });
  assert.deepEqual(await inspect([".feeds .destination + button"]), { canAdd: false, canRevoke: false });
});

test("reviewing a team bot’s Vault destination grants nothing until confirmed and the user can revoke it", { skip }, async () => {
  const steps = [".vault form .primary"];
  const inspect = () => run({ open: "vault", steps, width: 400 });
  assert.deepEqual(await inspect(), { review: "Always allow Potato?", approved: [] });
  steps.push(".grant-review .primary");
  assert.deepEqual(await inspect(), { approved: ["https://api.github.com/repos/example/mobile/issues"] });
  steps.push(".vault .destination + button");
  assert.deepEqual(await inspect(), { approved: [] });
});

test("a bot outside a team shows how to save its first skill", { skip }, async () => {
  const panel = await run({ open: "profile", steps: ["#settings-apps + .row button"] });
  assert.match(panel, /Only Potato/);
  assert.match(panel, /Import SKILL\.md/);
  assert.match(panel, /save a workflow/);
  assert.match(panel, /Private skills/);
});

test("an empty chat shows only its bot’s running rounds and live steps", { skip }, async () => {
  for (const reduced of [false, true]) {
    const seen = await run({ open: "running-rounds", reduced, steps: [".tool-activity button"] });
    assert.equal(seen.rows.length, 2);
    assert.match(seen.rows[0], /Morning news[\s\S]*Running/);
    assert.match(seen.rows[1], /Check disk[\s\S]*Running[\s\S]*Command/);
    assert.deepEqual(seen.moving, [!reduced]);
    assert.deepEqual(seen.steps, ["Read file Succeeded", "Command Running"]);
  }
});

test("chat shows real outcomes, respects reduced motion and only offers supported controls", { skip }, async () => {
  for (const reduced of [false, true]) {
    const open = { live: "working", canSteer: !reduced };
    const seen = await run({ open, reduced, steps: [".tool-activity button"] });
    assert.equal(seen.label, "Editing files");
    assert.equal(seen.sidebar, "Editing files");
    assert.equal(seen.moving, !reduced);
    assert.equal(seen.sweep, !reduced);
    assert.equal(seen.chatAnimationsOutsideRow, 0);
    assert.deepEqual(seen.steps, ["Failed", "Running"]);
    assert.deepEqual(seen.controls, open.canSteer ? ["Stop", "Send now", "Queue"] : ["Stop", "Queue"]);
  }
  const waiting = await run({ open: { live: "waiting" }, steps: [".tool-activity button"] });
  assert.equal(waiting.label, undefined);
  assert.equal(waiting.sidebar, "Needs you");
});

test("the chat animates the selected bot's custom icon and keeps the sidebar separate", { skip }, async () => {
  const seen = await run({ open: { live: "working", custom: true }, steps: [".tool-activity button"] });
  assert.equal(seen.icon, `guccibot://localhost/${encodeURIComponent("icon/" + view.bots[1].id)}?2`);
  assert.equal(seen.moving, true);
  assert.equal(seen.chatAnimationsOutsideRow, 0);
});

test("Gemini appears in Settings and names Antigravity on scheduled tasks", { skip }, async () => {
  const runner = "antigravity";
  const settings = await run({ open: "settings", runner, steps: [], width: 400 });
  assert.equal(settings.runner, "Gemini (Antigravity)");
  assert.equal(settings.overflow, false);
  const editor = await run({ open: "roundAdd", runner, steps: [] });
  assert.match(editor, /Schedule Round/);
  assert.match(editor, /Run in a separate thread/);
  assert.doesNotMatch(editor, /Advanced settings|Starting folder/);
});

test("Rules shows Round reports and can set or clear a bot override", { skip }, async () => {
  const { actions, history } = await run({ open: { permissions: "rules" }, width: 400 });
  assert.match(history, /2026.*Check disk.*Space available/s);
  assert.deepEqual(actions, ["alwaysAllow", null].map((computer) => ({ name: "chooseBotComputer", data: { id: view.current, computer } })));
});

test("Schedule Round confirms the runner and inherits bot permissions cleanly", { skip }, async () => {
  assert.deepEqual(await run({ open: { permissions: "roundAdd" } }), {
    label: "Schedule Round", task: "/nyhetskollen", consent: "Codex", runIn: "chat", hasAdvanced: false,
    access: { computer: null, folder: null, publish: false, skipApproval: false, mode: "bot", webSearch: true, allowSubagents: false, resume: false, retries: 0 },
  });
});

test("editing a Round toggles separate thread and preserves existing access and vault", { skip }, async () => {
  assert.deepEqual(await run({ open: { permissions: "roundEdit", request: "keep" }, width: 400 }), {
    cadence: "Sunday at 9:00 AM", overflow: false, consent: "Codex", runIn: "thread", vault: "feed",
    access: { computer: "neverAllow", folder: null, publish: false, skipApproval: false, mode: "bot", webSearch: true, allowSubagents: false, resume: false, retries: 0 },
  });
});

test("Settings offers all command modes and sends the selected default", { skip }, async () => {
  assert.deepEqual(await run({ open: { permissions: "settings" } }), {
    options: ["Full access", "Workspace only", "Auto", "Auto-accept edits", "Supervised", "Read-only"],
    action: { name: "chooseComputer", data: { computer: "fullAccess" } },
  });
});

test("task history shows the latest failure, steps and earlier checkpoints", { skip }, async () => {
  const { initial, text } = await run({ open: { permissions: "rounds" } });
  assert.deepEqual(initial, [true, false]);
  assert.match(text, /blocked.*Missing folder.*Stopped early.*Read file.*Failed.*partial.*Checked files.*Next file/is);
});
test("chat history confirms the selected conversation and scopes each action to the shown bot", { skip }, async () => {
  const result = await run({ open: "history", width: 400 });
  assert.equal(result.initiallyOn, false);
  assert.equal(result.safeFocus, true);
  assert.match(result.confirmation, /Dashboard review/);
  assert.deepEqual(result.actions, [
    { name: "autoChats", bot: view.current, on: true },
    { name: "deleteHistory", bot: view.current, thread: "older", archived: true },
    { name: "newChat", bot: view.current, thread: "current" },
  ]);
});

test("Settings Environments lists linked machines, creates pairing code, links a machine, and sets bot home", { skip }, async () => {
  const result = await run({ open: "environments", width: 400 });
  assert.equal(result.overflow, false);
  assert.match(result.text, /This machine[\s\S]*Online/);
  assert.match(result.text, /Mac Studio[\s\S]*14 ms[\s\S]*Claude Code[\s\S]*Codex/);
  assert.match(result.text, /Linux Box[\s\S]*Offline[\s\S]*T3 Code/);
  assert.match(result.text, /482913/);
  assert.deepEqual(result.homeOptions, ["This machine", "Mac Studio", "Linux Box (offline)"]);
  assert.deepEqual(result.actions, [
    { name: "createPairingCode", data: {} },
    { name: "dismissPairingCode", data: {} },
    { name: "unlinkEnvironment", data: { id: "mac-studio" } },
    { name: "linkEnvironment", data: { name: "", url: "", secret: "", code: "654321" } },
    { name: "linkEnvironment", data: { name: "Workstation", url: "http://127.0.0.1:4242", secret: "top-secret", code: null } },
    { name: "setBotHome", data: { bot: view.current, environment: "mac-studio" } },
    { name: "setBotHome", data: { bot: view.current, environment: null } },
  ]);
});
