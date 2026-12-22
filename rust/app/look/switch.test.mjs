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

/** Runs in the page: stands in for Rust where a page needs its answers. `app.drop` is the user dropping a file. */
function pretendApp() {
  const calls = [], heard = {};
  let file;
  window.app = {
    calls, importError: "Invalid bot bundle JSON",
    hearsDrops: () => heard.dropped?.size > 0,
    show(view) {
      window.demo.view = view;
      heard.view?.forEach((tell) => tell({ payload: view }));
    },
    drop(error, text) {
      file = { error, text };
      heard.dropped?.forEach((tell) => tell({ payload: null }));
    },
  };
  const answers = {
    view: () => window.demo.view,
    attach_dropped: () => calls.push("attach_dropped"),
    read_dropped() {
      if (file.error) throw file.error;
      return file.text;
    },
    import_bundle({ json }) {
      calls.push(json);
      if (window.app.importError) throw window.app.importError;
    },
  };
  const listen = async (name, tell) => {
    (heard[name] ??= new Set()).add(tell);
    return () => heard[name].delete(tell);
  };
  window.__TAURI__ = {
    core: { invoke: async (command, args) => answers[command]?.(args) ?? null, convertFileSrc: (path) => path },
    event: { listen }, app: { getVersion: async () => "1" }, window: { getCurrentWindow: () => ({ listen, isMaximized: async () => false }) },
  };
}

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
    if (window.demo.name === "update") {
      const sidebar = (await wait("nav .update")).innerText.trim();
      (await wait('nav button[aria-label="Settings"]')).click();
      return { sidebar, version: (await wait(".app-settings .value.selectable")).innerText };
    }
    if (window.demo.name === "choosing") {
      const sent = [], { invoke } = window.__TAURI__.core;
      window.__TAURI__.core.invoke = (command, args) => {
        if (command === "act" && args.act.do !== "look") sent.push(args.act);
        if (command === "open_link") sent.push(args.address);
        return invoke(command, args);
      };
      const models = [{ id: "a", name: "Fast", provider: "P" }, { id: "b", name: "Deep", provider: "P" }];
      const ready = (runner, name) => ({ runner, is: "ready", name, models, model: "a" });
      const claude = ready("claude", "Claude Code 2.1.352"), codex = ready("codex", "Codex 0.179.0");
      const show = async (...providers) => {
        window.app.show({ ...window.demo.view, agents: { ...window.demo.view.agents, providers } });
        await settle();
        return {
          chosen: document.querySelector('[name="provider"]:checked')?.value,
          rows: [...document.querySelectorAll(".provider-row")].map((row) => row.innerText.replace(/\s+/g, " ").trim()),
          canStart: !document.querySelector(".begin .primary").disabled,
        };
      };
      const press = async (name) => ([...document.querySelectorAll("button")].find((it) => it.innerText.trim() === name).click(), await settle());
      await wait(".choosing");
      const missing = (runner) => ({ runner, is: "missing" }), signedOut = { runner: "claude", is: "signedOut", problem: null };
      const nothing = await show(missing("claude"), missing("codex"));
      await press("Install");
      await press("Check again");
      const hasChat = !!document.querySelector(".composer, .picker");
      const early = await show({ runner: "claude", is: "checking" }, codex), both = await show(claude, codex);
      const one = await show(signedOut, codex);
      const button = document.querySelector('[aria-label="Sign in to Claude Code"]');
      button.focus();
      button.click();
      const signingIn = await show({ runner: "claude", is: "signingIn", page: "https://claude.ai/oauth/authorize", takesCode: true }, codex);
      const keepsFocus = document.activeElement.innerText.trim();
      await press("Browser didn’t open?");
      await press("Open the page");
      const code = document.querySelector('[name="code"]');
      code.value = "half";
      await press("Continue");
      code.value = "abc#def";
      await press("Continue");
      await press("Cancel");
      await show({ runner: "claude", is: "checking" }, codex);
      const signedIn = await show(claude, codex), focused = document.activeElement.value;
      document.querySelector('[value="claude"]').click();
      await settle();
      document.querySelector('.starting-model ui-combobox').dispatchEvent(new CustomEvent("valuechange", { detail: { value: "b", reason: "item-press" } }));
      await settle();
      await press("Start");
      return { nothing, hasChat, early: early.chosen, both: both.chosen, one, signingIn, keepsFocus, signedIn: signedIn.chosen, focused, sent };
    }
    if (window.demo.name === "broken") {
      const buttons = [...(await wait(".conversation")).querySelectorAll("button.push.large")].map((button) => button.innerText.trim());
      (await wait('nav button[aria-label="Settings"]')).click();
      const choice = await wait('select[aria-label="Run bots with"]');
      return { buttons, chosen: choice.closest(".choice").firstChild.innerText.trim(), text: document.querySelector(".app-settings").innerText.replace(/\s+/g, " ") };
    }
    if (steps?.[0] === "look") {
      const seen = async () => {
        await settle();
        const bodies = [...document.querySelectorAll(".appearance .shapes img, .stage .portrait img")];
        while (bodies.some((body) => !body.complete)) await settle();
        return {
          bodies: new Set(bodies.filter((body) => body.naturalWidth).map((body) => body.getAttribute("src"))).size,
          colors: [...new Set(bodies.map((body) => /-(\d+)\.webp$/.exec(body.src)[1]))],
          portrait: document.querySelector(".stage .portrait img").getAttribute("src"),
          eyes: document.querySelectorAll(".stage .portrait .eye").length,
        };
      };
      await wait(".stage .portrait");
      const start = await seen();
      (await wait('input[aria-label="Lime"]')).click();
      const lime = await seen();
      (await wait('input[aria-label="Luna"]')).click();
      return { start, lime, luna: await seen(), colors: document.querySelectorAll(".swatches input").length };
    }
    if (window.demo.name === "import-bot") {
      const { calls, drop } = window.app;
      const form = () => ({
        text: document.querySelector(".bundle-import textarea")?.value,
        error: document.querySelector('.bundle-import [role="alert"]')?.innerText.trim(),
        calls: calls.splice(0),
      });
      await wait("nav button.bot");
      if (steps[0] === "chat") {
        // The page starts to listen only after it's drawn.
        while (!window.app.hearsDrops()) await new Promise((done) => setTimeout(done, 20));
        drop();
        await settle();
        return form();
      }
      (await wait('button[aria-label="New Bot"]')).click();
      await wait(".setup");
      drop("Drop one .json file.");
      await wait('.bundle-import [role="alert"]');
      const refused = form();
      drop(null, "{broken");
      await settle();
      const dropped = form();
      const send = async () => {
        document.querySelector(".bundle-import .primary").click();
        await settle();
        return form();
      };
      const failed = await send();
      window.app.importError = null;
      const imported = await send();
      return { refused, dropped, failed, imported };
    }
    if (window.demo.name === "app-icon") {
      const picked = [];
      console.log = (name, data) => name === "chooseAppIcon" && picked.push(data.icon);
      const row = await wait(".app-icon"), preview = row.querySelector(".app-icon-now img:first-child");
      const start = { checked: row.querySelector(":checked").ariaLabel, picture: preview.getAttribute("src") };
      while (!preview.complete) await settle();
      for (const name of steps) row.querySelector(`input[aria-label="${name}"]`).click();
      return { ...start, isThere: preview.naturalWidth > 0, picked };
    }
    if (steps?.[0] === "search") {
      const actions = [];
      console.log = (name, data) => actions.push({ name, data });
      const press = (key) => document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
      const search = async (label, query, key = "Enter") => {
        (await wait(`button[aria-label="${label}"]`)).click();
        await wait(`input[aria-label="Search ${label}"]`);
        await settle();
        document.execCommand("insertText", false, query);
        await settle();
        press(key);
        await settle();
      };
      if (steps[1] === "schedule") {
        const click = async (selector) => {
          (await wait(selector)).click();
          await settle();
        };
        const cadence = () => document.querySelector(".round-interval small").innerText;
        const [,, kind, hour, minute, period] = steps;
        await click(`[name=frequency][value=${kind}]`);
        if (hour) await search("Hour", hour);
        if (minute) await search("Minute", minute);
        if (period === "PM") await click(".clock-time .segments label:last-child");
        const shown = cadence();
        const sheet = document.querySelector("dialog");
        const overflow = sheet.scrollWidth > sheet.clientWidth;
        await click(".round-actions .default");
        const { minutes, schedule } = actions.find((a) => a.name === "saveRound").data;
        return { shown, overflow, minutes, schedule };
      }
      if (steps[1] === "profile") {
        await search("Brain", "Codex");
        await search("Voice", "Alfie", "Escape");
        await search("Voice", "Zoey");
        return actions.filter(({ name }) => ["chooseModel", "chooseVoice"].includes(name));
      }
      if (steps[1] === "dismiss") {
        const draft = await wait('textarea[aria-label="Message"]');
        draft.focus();
        document.execCommand("insertText", false, "Keep this");
        (await wait('button[aria-label="Compose guide"]')).click();
        await wait('.compose-guide input[aria-label="Search bots"]:focus');
        document.execCommand("insertText", false, "no such bot");
        await settle();
        press("Escape");
        await settle();
        return { closed: !document.querySelector("dialog"), focused: document.activeElement === draft, text: draft.value };
      }
      if (steps[1] === "insert") {
        const draft = await wait('textarea[aria-label="Message"]');
        draft.focus();
        document.execCommand("insertText", false, "Please ask");
        const guide = await wait('button[aria-label="Compose guide"]');
        guide.click();
        await wait('.compose-guide input[aria-label="Search bots"]:focus');
        document.execCommand("insertText", false, "Chef");
        await settle();
        press("Enter");
        await settle();
        guide.click();
        (await wait(".guide-modes button:nth-child(2)")).click();
        await wait('.compose-guide input[aria-label="Search skills"]:focus');
        document.execCommand("insertText", false, "poteto");
        await settle();
        (await wait(".compose-guide ui-command-item[data-highlighted]")).click();
        await settle();
        return { text: draft.value, sent: actions.some(({ name }) => name === "submit") };
      }
      if (steps[1] === "weekly") {
        const draft = await wait('textarea[aria-label="Message"]');
        (await wait('button[aria-label="Compose guide"]')).click();
        (await wait(".guide-modes button:last-child")).click();
        await search("Skill", "poteto");
        await search("Project", "My project");
        (await wait(".guide-actions button.default:enabled")).click();
        await settle();
        const text = draft.value;
        document.execCommand("undo");
        return { text, undone: draft.value, sent: actions.some(({ name }) => name === "submit") };
      }
      if (steps[1] === "round") {
        const task = await wait("#round-task");
        await search("Skill", "poteto");
        const picked = task.value, opens = [];
        for (const text of ["/", "Check /"]) {
          task.focus();
          task.select();
          document.execCommand("insertText", false, text);
          await settle();
          opens.push(!!document.querySelector("#skills"));
        }
        return { task: picked, opens, editing: !!document.querySelector(".round-editor") };
      }
      if (steps[1] === "connections") {
        (await wait('button[aria-label="Bot settings"]')).click();
        const panel = await wait(".bot-panel");
        const chat = document.querySelector(".conversation");
        const besideChat = !chat.inert && chat.getBoundingClientRect().right <= panel.getBoundingClientRect().left;
        (await wait("#settings-apps + .row button")).click();
        const filter = await wait('.skill-filter input');
        filter.focus();
        document.execCommand("insertText", false, "lint");
        await settle();
        const matches = [...document.querySelectorAll(".skill-connection")].map((row) => row.innerText);
        (await wait(".skill-filter button")).click();
        await settle();
        const total = document.querySelectorAll(".skill-connection").length;
        const scope = async (index) => {
          (await wait(`.skill-tools label:nth-child(${index})`)).click();
          await settle();
          return [...document.querySelectorAll(".skill-copy")].map((row) => row.innerText.split("\n")[0]);
        };
        const local = await scope(2);
        const toggle = async (name) => {
          (await wait(`.skill-connection [aria-label="/${name}"]`)).click();
          await settle();
        };
        await toggle("poteto-mode");
        const none = await scope(3);
        (await wait('[aria-label="Close Skills"]')).click();
        await settle();
        const count = (await wait("#settings-apps + .row button")).innerText.trim();
        (await wait("#settings-apps + .row button")).click();
        const off = !(await wait('.skill-connection [aria-label="/poteto-mode"]')).checked;
        await toggle("style");
        const privateOnly = await scope(3);
        await scope(1);
        await toggle("poteto-mode");
        const enabled = await scope(3);
        (await wait('[aria-label="Close Skills"]')).click();
        await settle();
        return { besideChat, matches, total, local, none, count, off, privateOnly, enabled, profile: !!document.querySelector("#settings-apps") };
      }
    }
    if (steps?.[0] === "palette") {
      const field = await wait('textarea[aria-label="Message"]');
      field.focus();
      document.execCommand("insertText", false, "Unsent draft");
      const switches = [];
      console.log = (name, data) => { if (name === "switchTo") switches.push(data.id); };
      const press = (key, modifiers) => document.activeElement.dispatchEvent(
        new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...modifiers }));
      press("k", navigator.platform.startsWith("Mac") ? { metaKey: true } : { ctrlKey: true });
      await wait('dialog[aria-label="Command palette"] input');
      await settle();
      document.execCommand("insertText", false, steps[1]);
      await settle();
      if (steps[1] === "no matches") {
        press("Escape");
        await settle();
        return { closed: !document.querySelector("dialog"), focused: document.activeElement === field, draft: field.value };
      }
      press("Enter");
      if (steps[1] === "Chef") {
        await settle();
        return { switches, closed: !document.querySelector("dialog"), draft: field.value };
      }
      await wait("section.rounds");
      return { closed: !document.querySelector("dialog"), draft: field.value };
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
      (await wait('.app-settings [aria-label="Close Settings"]')).click();
      (await wait('button[aria-label="Bot settings"]')).click();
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
      if (steps[0] === "chips") {
        type("/poteto-mode @Chef check");
        (await wait('button[aria-label="Remove @Chef"]')).click();
        await settle();
        const withoutBot = field.value;
        document.execCommand("undo");
        await settle();
        const restored = field.value;
        (await wait('button[aria-label="Remove /poteto-mode"]')).click();
        return { withoutBot, restored, withoutSkill: field.value, sent: actions.includes("submit") };
      }
      if (steps[0] === "mentions") {
        type("@Ch");
        const hit = await wait('#tags [aria-selected="true"] mark');
        const animated = hit.closest("button").querySelector(".face").getAnimations().length > 0;
        press("Enter");
        await settle();
        type("@");
        const recent = await wait("#tags .suggestion-group");
        return { match: hit.textContent, animated, recent: recent.textContent, text: field.value };
      }
      if (steps[0] === "weekly" || steps[0] === "guided") {
        type("Every Sunday, run /pot");
        await wait('#skills [aria-selected="true"]');
        press("Tab");
        if (steps[0] === "guided") {
          await wait(".suggestion-next");
          press("Tab");
        } else {
          type("on ");
          type("@");
        }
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
      const write = async (text) => {
        for (const letter of text) {
          type(letter);
          await new Promise((done) => setTimeout(done));
        }
      };
      const menu = () => wait('#skills [aria-selected="true"]');
      const isOpen = async () => {
        await settle();
        return !!document.querySelector("#skills");
      };
      // The text with its caret or selection.
      const shown = () => {
        const { value, selectionStart: from, selectionEnd: to } = field;
        return `${value.slice(0, from)}|${from === to ? "" : `${value.slice(from, to)}|`}${value.slice(to)}`;
      };
      const show = (text) => {
        const [before, chosen, after] = text.split("|");
        field.select();
        type(before + chosen + (after ?? ""));
        field.setSelectionRange(before.length, before.length + (after == null ? 0 : chosen.length));
      };
      const removable = () => [...document.querySelectorAll(".mirror .remove-token")].map((button) => button.ariaLabel);
      if (steps[0] === "sentence") {
        await write(steps[1]);
        await menu();
        const offered = options();
        await write("pot");
        await settle();
        const matches = options();
        const accepted = press("Enter");
        const closed = !await isOpen();
        const picked = shown();
        document.execCommand("undo");
        await settle();
        return { offered, matches, accepted, closed, picked, undone: field.value, sent: actions.includes("submit") };
      }
      if (steps[0] === "places") {
        window.demo.skills.push({ name: "style", description: "Run lint checks" });
        const picked = [];
        for (const text of steps.slice(1)) {
          show(text);
          await write("/sty");
          (await menu()).dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
          document.querySelector('#skills [aria-selected="true"]').click();
          await settle();
          picked.push(shown());
        }
        return { picked, isFocused: document.activeElement === field, sent: actions.includes("submit") };
      }
      if (steps[0] === "text") {
        const seen = [];
        for (const text of steps.slice(1)) {
          field.select();
          await write(text);
          const open = await isOpen();
          press("Enter");
          seen.push({ text: field.value, open, sent: actions.splice(0).includes("submit") });
        }
        return seen;
      }
      if (steps[0] === "opening") {
        const paste = (text) => {
          field.setRangeText(text, field.selectionStart, field.selectionEnd, "end");
          field.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertFromPaste" }));
        };
        await write("Please run ");
        paste("/");
        const pasted = await isOpen();
        await write("pot/");
        document.execCommand("delete");
        const erased = await isOpen();
        show("Please run |this| now");
        await write("/");
        await menu();
        const replaced = shown();
        field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, keyCode: 229, bubbles: true, cancelable: true }));
        await settle();
        const composing = shown();
        // What WebKit does when an input method is done with a word.
        const end = (inputType, data, from) => {
          field.setRangeText(data ?? "", from, field.selectionEnd, "end");
          field.dispatchEvent(new InputEvent("input", { bubbles: true, inputType, data }));
        };
        end("deleteCompositionText", null, 11);
        end("insertFromComposition", "/", 11);
        await menu();
        const composed = shown();
        const dismissed = press("Escape") && !await isOpen();
        await write("po");
        const typedOn = await isOpen();
        field.click();
        await menu();
        return { pasted, erased, replaced, composing, composed, dismissed, typedOn, text: shown(), sent: actions.includes("submit") };
      }
      if (steps[0] === "inline") {
        window.demo.skills.push({ name: "style", description: "Run lint checks" }, { name: "lint-fix", description: "Fix them" });
        const text = "/style first, not /unknown or a/style\n/style check /style, /style /poteto-mode Ty /lint-fix, end with @Chef";
        const letters = () => {
          const mirror = document.querySelector(".mirror"), start = mirror.getBoundingClientRect(), found = [];
          const nodes = document.createTreeWalker(mirror, NodeFilter.SHOW_TEXT);
          while (nodes.nextNode()) {
            const range = document.createRange(), node = nodes.currentNode;
            for (let i = 0; i < node.length; i++) {
              range.setStart(node, i);
              range.setEnd(node, i + 1);
              const box = range.getBoundingClientRect();
              if (node.data[i].trim()) found.push([node.data[i], box.left - start.left, box.top - start.top]);
            }
          }
          return found;
        };
        // How far any letter is from its place in the text without chips, over many widths.
        const place = field.parentElement, widths = Array.from({ length: 260 }, (_, i) => 130 + i);
        const measure = () => widths.map((width) => {
          place.style.width = `${width}px`;
          return letters();
        });
        type(text);
        field.setSelectionRange(1, 1);
        await wait(".skill-token");
        await settle();
        const labels = removable(), drawn = measure(), skills = window.demo.skills;
        window.demo.skills = [];
        await wait(".mirror:not(:has(.skill-token))");
        const plain = measure();
        const off = Math.max(...drawn.flatMap((all, w) => all.map(([letter, x, y], i) =>
          letter === plain[w][i][0] ? Math.max(Math.abs(x - plain[w][i][1]), Math.abs(y - plain[w][i][2])) : Infinity)));
        place.style.width = "";
        window.demo.skills = skills;
        await wait(".skill-token");
        await settle();
        const button = document.querySelector('[aria-label="Remove /poteto-mode"]'), box = button.getBoundingClientRect();
        const isOnTop = button.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2));
        button.click();
        await settle();
        return { labels, off, isOnTop, text: field.value, left: removable(), sent: actions.includes("submit") };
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
      // The field keeps room for the chip, so the text after it is where the field's own is.
      const probe = document.createElement("div"), range = document.createRange();
      Object.assign(probe.style, { position: "absolute", inset: 0, whiteSpace: "pre-wrap", textIndent: field.style.textIndent });
      probe.textContent = field.value;
      field.parentElement.append(probe);
      const x = (node, at) => {
        range.setStart(node, at);
        range.setEnd(node, at + 1);
        return range.getBoundingClientRect().left;
      };
      const isAligned = Math.abs(x(probe.firstChild, 13) - x(document.querySelector(".mirror > span:last-child").firstChild, 1)) < 1;
      probe.remove();
      const picked = { accepted, command: field.value, chip: label(), isAligned, sent: actions.includes("submit") };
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
        rows[0].querySelector("summary").click();
        rows[0].querySelector("button").click();
        rows[1].querySelector("summary").click();
        await settle();
        const card = panel.closest(".round-card");
        const enabled = [...card.querySelectorAll('[role="switch"], .round-tools button')].every((control) => !control.disabled);
        const problems = [...rows[0].querySelectorAll(".diagnostic.problem")].map((line) => line.innerText);
        return { initial, problems, text: panel.innerText, enabled, warning: card.querySelector(".round-error")?.innerText ?? null };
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
    if (window.demo.name === "markdown") {
      const log = await wait(".transcript");
      const fits = (root) => [...root.querySelectorAll(".message, .message-body, .markdown, pre, .reader-body")].every((el) => {
        const box = el.getBoundingClientRect();
        return box.left >= root.getBoundingClientRect().left - 1 && box.right <= root.getBoundingClientRect().right + 1
          && el.scrollWidth <= el.clientWidth + 1;
      });
      const preview = fits(log);
      (await wait(".mine .more")).click();
      await settle();
      const expanded = fits(log) && !document.querySelector(".mine .folded");
      (await wait(".mine .read")).click();
      const reader = await wait("dialog[open]");
      const formatted = {
        fits: fits(reader), title: reader.querySelector("h1").textContent,
        tasks: [...reader.querySelectorAll('[role="img"]')].map((item) => item.ariaLabel),
        tag: reader.querySelector(".tag")?.textContent,
        alignment: getComputedStyle(reader.querySelector("td:last-child")).textAlign,
        embeds: reader.querySelectorAll("img, iframe, a").length,
      };
      const copies = [];
      console.log = (command, data) => { if (command === "copy") copies.push(data.text); };
      reader.querySelector(".snippet .copy").click();
      reader.querySelector(".reader-tools .copy").click();
      reader.querySelector(".reader-tools [aria-pressed=false]").click();
      const source = await wait(".reader-body > pre");
      const unchanged = source.textContent === window.demo.view.lines[1].text && fits(reader);
      const copied = copies[0] === reader.closest(".message-body").querySelector("pre code").textContent && copies[1] === source.textContent;
      reader.querySelector('[aria-label="Close reader"]').click();
      await settle();
      return { preview, expanded, formatted, unchanged, copied, closed: !document.querySelector("dialog"),
        plain: log.querySelector(".plain-message")?.textContent };
    }
    if (window.demo.name === "handoffs") {
      const log = await wait('[role="log"]');
      const row = (selector) => log.querySelector(selector).innerText.replace(/\s+/g, " ").trim();
      return {
        sent: row(".sent .byline"), expanded: row(".sent .markdown"),
        incoming: row(".incoming .byline"), message: row(".incoming p"),
        report: row(".report .outcome"), failed: row('[data-failed="true"] .outcome'),
        thread: row(".incoming:last-child .byline"),
      };
    }
    if (window.demo.name === "request") {
      const card = await wait(".approval.permission");
      await settle();
      const isShown = (element) => {
        const { top, bottom } = card.getBoundingClientRect(), it = element.getBoundingClientRect();
        return it.top >= top && it.bottom <= bottom;
      };
      const look = () => ({ command: isShown(card.querySelector(".input")), allow: isShown(card.querySelector(".default")) });
      const start = look();
      card.scrollTop = card.scrollHeight;
      return { start, end: look(), usable: !document.querySelector(".conversation").inert };
    }
    if (window.demo.name === "running-rounds") {
      const log = await wait('[role="log"]');
      return {
        rows: [...log.querySelectorAll('[role="status"]')].map((row) => [
          row.querySelector(".run-owner").innerText.replace(/\s+/g, " "), row.querySelector("strong").innerText,
          row.querySelector(".current-tool")?.innerText ?? null,
        ]),
        moving: [...document.querySelectorAll(".picker .face, [role=log] .face")].map((face) => !!face.getAnimations().length),
        steps: [...log.querySelectorAll(".tool-activity li")].map((step) => step.innerText.replace(/\s+/g, " ")),
      };
    }
    if (window.demo.name === "live") {
      const row = document.querySelector(".working");
      return {
        label: row?.innerText.trim(),
        sidebar: document.querySelector("nav .bot-activity")?.innerText.trim(),
        header: document.querySelector(".picker .who small")?.innerText.trim(),
        greeting: document.querySelector(".greeting .hint")?.innerText.trim(),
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
        tabs: tabs.map((tab) => tab.textContent.trim()),
        selected: tabs.find((tab) => tab.querySelector(":checked"))?.textContent.trim(),
        appPage: settings.matches(".app-settings") && !document.querySelector(".bot-panel") &&
          settings.clientWidth === document.querySelector("main").clientWidth && document.querySelector(".conversation").inert,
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
      if (steps?.[0] === "search") {
        demo.view = structuredClone(view);
        demo.view.agents.runner = "codex";
        demo.view.localProjects = ["GucciBot", "My project"];
        demo.skills = [{ name: "poteto-mode", description: "Review a change" }];
        if (steps[1] === "connections") demo.connections = {
          owned: demo.skills, private: [{ name: "style", description: "Run lint checks" }], enabled: ["poteto-mode"],
        };
      }
      if (open === "vault-link" || open === "vault-existing") {
        Object.assign(demo, { name: open, open: "vault", vault: ["NEWS_BOT_TOKEN"], grants: [], view: structuredClone(view) });
        demo.view.agents.runner = "codex";
        demo.view.agents.computer = "fullAccess";
        if (open === "vault-existing") {
          demo.grants.push({ id: "feed", name: "NEWS_BOT_TOKEN", auth: "bearer", url: "https://example.com/feed" });
        }
      }
      if (open?.appIcon) {
        Object.assign(demo, { name: "app-icon", open: "settings", view: { ...view, appIcon: open.appIcon } });
      }
      if (open?.update) Object.assign(demo, { name: "update", version: "1.2.3", update: open.update });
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
            { started: 3000, finished: 4000, outcome: "blocked", report: "Stopped early", diagnostics: ["Missing folder", "Command requested",
              "Permission allowed", "Permission denied", "Approval granted", "Command exited with code 0", "Command exited with code 1",
              "Vault command exited with code 0 · output truncated at 64 KiB", "Command timed out", "Notebook finished", "Notebook failed",
              "Reported coverage: 3/3 verified, 0 blocked, 0 pending.", "Reported coverage: 2/3 verified, 1 blocked, 0 pending."],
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
      if (open === "markdown") {
        demo.name = open;
        const doc = [
          "# Weekly plan", "Check with **@Chef**", "- [x] Compile\n- [ ] Publish",
          "| Platform | Owner | Status | Notes | Issues |\n|---|---|---|---|---:|\n| Windows | Team | Ready | Review | 2 |",
          "```json\n" + JSON.stringify({ data: "x".repeat(450) }) + "\n```",
          "<img src='no.png'>", "[unsafe](javascript:alert)", "![example](https://example.org/image.png)",
        ].join("\n\n");
        demo.view = { ...view, lines: ["hello  there\nhi", doc, doc].map((text, id) =>
          ({ id, kind: { type: id === 2 ? "reply" : "user" }, text, images: [], imageCount: 0 })) };
      }
      if (open === "handoffs") {
        demo.name = open;
        const line = (id, type, name, text) => ({ id, kind: { type, name }, text, images: [], imageCount: 0 });
        demo.view = { ...view, current: view.bots[0].id, lines: [
          line(1, "sent", view.bots[1].name, "Check the report"),
          line(2, "note", null, `${view.bots[1].name} sent: “All **done**”`),
          line(3, "news", "Round · Daily", "Ready"),
          line(4, "news", "Round failed · Monitor", "Offline"),
          line(5, "news", view.bots[1].name, "A thread with the same name"),
        ] };
      }
      if (open?.broken) {
        demo.name = "broken";
        demo.view = structuredClone(view);
        demo.view.phase = { is: "broken", text: "Trouble" };
        demo.view.isUsable = demo.view.isConnected = false;
        Object.assign(demo.view.agents, open.broken);
      }
      if (open === "choosing") {
        demo.name = open;
        demo.open = null;
        demo.view = structuredClone(view);
        demo.view.phase = { is: open };
        demo.view.isUsable = false;
        demo.view.agents.isUndecided = true;
      }
      if (open === "importBot") {
        demo.name = "import-bot";
        demo.open = null;
      }
      if (open?.asks) {
        demo.name = "request";
        demo.open = open.panel;
        demo.view = structuredClone(view);
        demo.view.agents.approvals = [{ thread: "t", request: "r", title: "Potato", tool: "Bash", input: "rm -rf ~/Documents/old",
          about: "Clears out what the last run left behind. ".repeat(open.asks), note: null, always: "Run commands that start with “rm”" }];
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
        const turn = open.done ? null : open.live, step = turn === "working" ? "Editing files" : null;
        Object.assign(live.bots.find((bot) => bot.id === live.current), { activity: turn, turn, step });
        if (!open.background) live.phase.is = "thinking";
        else if (step) Object.assign(live, { mood: "thinking", status: step });
        live.canSteer = open.canSteer;
        live.draft.text = "Check the tests";
        live.lines.push({ id: 8, kind: { type: "activity", name: [
          { run: "r", id: "1", tool: "command", status: "failed" },
          { run: "r", id: "2", tool: "edit", status: "running" },
        ] } });
        if (open.empty) live.lines = [];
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
        <script>window.demo = ${JSON.stringify({ view, open: open?.live || open?.asks || open?.broken ? null : open, ...demo })}</script>
        ${["importBot", "choosing"].includes(open) ? `<script>(${pretendApp})()</script>` : ""}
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
    // On Windows the size includes the window's borders.
    "--no-first-run", "--no-sandbox", `--user-data-dir=${profile}`, `--window-size=${width + (process.platform === "win32" ? 16 : 0)},700`,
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

test("profile searches by provider and voice, and Escape discards a pending choice", { skip }, async () => {
  assert.deepEqual(await run({ open: "profile", steps: ["search", "profile"], width: 460 }), [
    { name: "chooseModel", data: { id: "codex/gpt-6.1-terra" } },
    { name: "chooseVoice", data: { name: "Zoey" } },
  ]);
});

test("T3 Code is only offered in place of an agent where it's installed", { skip }, async () => {
  const claude = { runner: "claude", problem: "Trouble", hasT3Code: false };
  const without = await run({ open: { broken: claude } });
  assert.deepEqual([without.buttons, without.chosen], [["Try Again"], "Claude Code"]);
  assert.match(without.text, /To let bots start threads, connect T3 Code\./);
  assert.match(without.text, /T3 Code Connect… Optional\./);
  assert.deepEqual((await run({ open: { broken: { ...claude, hasT3Code: true } } })).buttons, ["Use T3 Code", "Try Again"]);
  const undecided = await run({ open: { broken: { isUndecided: true, hasT3Code: false } } });
  assert.deepEqual([undecided.buttons, undecided.chosen], [["Try Again"], "Not chosen yet"]);
  assert.match(undecided.text, /T3 Code Connect… Optional/);
});

test("the first start shows every provider, signs in and starts with the picked one and its model", { skip }, async () => {
  const { nothing, hasChat, early, both, one, signingIn, keepsFocus, signedIn, focused, sent } = await run({ open: "choosing" });
  assert.deepEqual(nothing, { rows: ["Claude Code Not installed Install", "Codex Not installed Install"], canStart: false });
  assert.equal(hasChat, false);
  assert.deepEqual([early, both], ["codex", "claude"], "the first in the list, once all are known");
  assert.deepEqual(one, { chosen: "codex", rows: ["Claude Code Not signed in Sign in", "Codex Ready · 0.179.0"], canStart: true });
  assert.equal(signingIn.rows[0], "Claude Code Continue in your browser. Cancel Browser didn’t open?");
  assert.deepEqual([keepsFocus, signedIn, focused], ["Cancel", "codex", "claude"], "signing in to another doesn't change the choice");
  assert.deepEqual(sent, [
    "https://claude.com/claude-code",
    { do: "checkAgents" },
    { do: "signIn", runner: "claude" },
    "https://claude.ai/oauth/authorize",
    { do: "giveCode", runner: "claude", code: "abc#def" },
    { do: "cancelSignIn", runner: "claude" },
    { do: "startWith", runner: "claude", model: "b" },
  ]);
});

test("an agent that was signed out can be signed in to where it's missed", { skip }, async () => {
  const provider = { runner: "claude", is: "signedOut", problem: null };
  const claude = { runner: "claude", problem: "Trouble", hasT3Code: false, providers: [provider] };
  const signedOut = await run({ open: { broken: claude } });
  assert.deepEqual(signedOut.buttons, ["Try Again", "Sign in"]);
  assert.match(signedOut.text, /Trouble Sign in/);
  const signingIn = await run({ open: { broken: { ...claude, providers: [{ ...provider, is: "signingIn", page: null }] } } });
  assert.deepEqual(signingIn.buttons, []);
  assert.match(signingIn.text, /Continue in your browser\. Cancel/);
});

test("a new bot starts as its own artwork, and picking a color or a shape changes the pictures of all of them", { skip }, async () => {
  // The bots here have a shape and a color of their own already, so it gets the next shape whose color is free.
  assert.deepEqual(await run({ open: "newBot", steps: ["look"], width: 1040 }), {
    start: { bodies: 12, colors: ["3"], portrait: "faces/7-3.webp", eyes: 2 },
    lime: { bodies: 12, colors: ["12"], portrait: "faces/7-12.webp", eyes: 2 },
    luna: { bodies: 12, colors: ["12"], portrait: "faces/11-12.webp", eyes: 2 },
    colors: 13,
  });
});

test("a development build says so where a release offers updates", { skip }, async () => {
  assert.deepEqual(await run({ open: { update: { stage: "development" } } }), { sidebar: "Dev build", version: "1.2.3 (dev build)" });
  assert.deepEqual(await run({ open: { update: { stage: "idle" } } }), { sidebar: "Check for updates", version: "1.2.3" });
});

test("importing a bot tells what's wrong on its own form, which stays until it works", { skip }, async () => {
  assert.deepEqual(await run({ open: "importBot", steps: ["newBot"], width: 1040 }), {
    refused: { text: "", error: "Drop one .json file.", calls: [] },
    dropped: { text: "{broken", calls: [] },
    failed: { text: "{broken", error: "Invalid bot bundle JSON", calls: ["{broken"] },
    imported: { calls: ["{broken"] },
  });
});

test("files dropped on a chat are attached to its message", { skip }, async () => {
  assert.deepEqual(await run({ open: "importBot", steps: ["chat"], width: 1040 }), { calls: ["attach_dropped"] });
});

test("the app icon takes the color picked in settings, or the look of the current bot", { skip }, async () => {
  const platform = process.platform === "darwin" ? "mac" : "windows";
  assert.deepEqual(await run({ open: { appIcon: { color: 0 } }, steps: ["Lime", "Current bot"] }),
    { checked: "Blue", picture: `app-icons/${platform}-0.webp`, isThere: true, picked: [{ color: 12 }, "bot"] });
  assert.deepEqual(await run({ open: { appIcon: { color: 6 } }, steps: [] }),
    { checked: "Coral", picture: `app-icons/${platform}-6.webp`, isThere: true, picked: [] });
  const { checked, picture } = await run({ open: { appIcon: "bot" }, steps: ["Blue"] });
  assert.equal(checked, "Current bot");
  assert.match(picture, /^faces\//);
});

test("the composer drafts a quoted weekly project request in one undoable edit", { skip }, async () => {
  assert.deepEqual(await run({ steps: ["search", "weekly"], width: 460 }),
    { text: 'Every Monday, run /poteto-mode on @"My project"', undone: "", sent: false });
});

test("Escape closes a filtered compose guide and returns to the unchanged draft", { skip }, async () => {
  assert.deepEqual(await run({ steps: ["search", "dismiss"] }), { closed: true, focused: true, text: "Keep this" });
});

test("the composer adds a mention and skill around an existing draft without sending", { skip }, async () => {
  assert.deepEqual(await run({ steps: ["search", "insert"] }),
    { text: "/poteto-mode Please ask @Chef ", sent: false });
});

test("a Round skill choice keeps the instructions, and only its start offers skills", { skip }, async () => {
  assert.deepEqual(await run({ open: { permissions: "roundEdit" }, steps: ["search", "round"] }),
    { task: "/poteto-mode Check disk space", opens: [true, false], editing: true });
});

test("the right profile panel toggles both bot-owned and shared skills without leaving chat", { skip }, async () => {
  const { besideChat, matches, total, local, none, count, off, privateOnly, enabled, profile } =
    await run({ width: 1240, steps: ["search", "connections"] });
  assert.equal(besideChat, true);
  assert.equal(matches.length, 1);
  assert.match(matches[0], /style/);
  assert.equal(total, 2);
  assert.deepEqual(local, ["/poteto-mode"]);
  assert.deepEqual(none, []);
  assert.equal(count, "0 connected");
  assert.equal(off, true);
  assert.deepEqual(privateOnly, ["/style"]);
  assert.deepEqual(enabled, ["/poteto-mode", "/style"]);
  assert.equal(profile, true);
});

test("the command palette switches bots once without changing the draft", { skip }, async () => {
  const chef = view.bots.find((bot) => bot.name === "Chef");
  assert.deepEqual(await run({ steps: ["palette", "Chef"], width: 460 }),
    { switches: [chef.id], closed: true, draft: "Unsent draft" });
});

test("the command palette opens Rounds from chat", { skip }, async () => {
  assert.deepEqual(await run({ steps: ["palette", "Rounds"] }), { closed: true, draft: "Unsent draft" });
});

test("Escape dismisses a palette search and returns to the unsent draft", { skip }, async () => {
  assert.deepEqual(await run({ steps: ["palette", "no matches"] }),
    { closed: true, focused: true, draft: "Unsent draft" });
});

test("chips remove only the chosen token and support Undo", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["chips"] }), {
    withoutBot: "/poteto-mode check", restored: "/poteto-mode @Chef check", withoutSkill: "@Chef check", sent: false,
  });
});

test("mentions highlight matches, remember the last bot and respect reduced motion", { skip }, async () => {
  for (const reduced of [false, true]) {
    assert.deepEqual(await run({ open: "skills", steps: ["mentions"], reduced }),
      { match: "Ch", animated: !reduced, recent: "Recent", text: "@Chef @" });
  }
});

test("Tab after a weekly skill offers local projects without sending", { skip }, async () => {
  const { text, sent } = await run({ open: "skills", steps: ["guided"] });
  assert.equal(text, "Every Sunday, run /poteto-mode on @GucciBot ");
  assert.equal(sent, false);
});

test("weekly requests complete the skill and project without submitting", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["weekly"] }), {
    project: "GucciBot", text: "Every Sunday, run /poteto-mode on @GucciBot ", sent: false,
  });
});

test("Tab completes a chat skill and typed commands show the same chip", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: [] }), {
    picked: { accepted: true, command: "/poteto-mode check this", chip: true, isAligned: true, sent: false },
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

test("a slash inside a sentence offers skills, and one pick puts the name there in one undoable step", { skip }, async () => {
  const text = "I want you to create a bot called shipper inside the GucciBot team, his primary task is to run /";
  assert.deepEqual(await run({ open: "skills", steps: ["sentence", text] }), {
    offered: ["/poteto-mode"], matches: ["/poteto-mode"], accepted: true, closed: true,
    picked: `${text}poteto-mode |`, undone: `${text}pot`, sent: false,
  });
});

test("a skill clicked in the menu goes where the slash is and keeps the text around it", { skip }, async () => {
  const cases = [
    ["Run | now", "Run /style |now"],
    ["One\ntwo |three", "One\ntwo /style |three"],
    ["One |\ntwo", "One /style|\ntwo"],
    ["Run |, then stop", "Run /style|, then stop"],
    ["|Check it", "/style |Check it"],
    ["Run /poteto-mode and |", "Run /poteto-mode and /style |"],
    ["Run |this one| now", "Run /style |now"],
  ];
  assert.deepEqual(await run({ open: "skills", steps: ["places", ...cases.map(([before]) => before)] }),
    { picked: cases.map(([, after]) => after), isFocused: true, sent: false });
});

test("links, paths and dates open no menu at their end and are sent as typed", { skip }, async () => {
  const texts = ["See https://x.com/y", "Open /usr/bin", "a/b", "file.txt/other", "On 1/2", "Look in /tmp", "Either and/or", "Go to /pot/"];
  assert.deepEqual(await run({ open: "skills", steps: ["text", ...texts] }), texts.map((text) => ({ text, open: false, sent: true })));
});

test("only a typed slash opens the menu inside a sentence, and Escape keeps it closed", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["opening"] }), {
    pasted: false, erased: false, replaced: "Please run /| now", composing: "Please run /| now",
    composed: "Please run /| now", dismissed: true, typedOn: false, text: "Please run /po| now", sent: false,
  });
});

test("every skill in a message has a chip that removes only itself and moves no text", { skip }, async () => {
  const { off, ...seen } = await run({ open: "skills", steps: ["inline"] });
  assert.deepEqual(seen, {
    labels: ["Remove /style", "Remove /style", "Remove /style", "Remove /style", "Remove /poteto-mode", "Remove /lint-fix", "Remove @Chef"],
    isOnTop: true, text: "/style first, not /unknown or a/style\n/style check /style, /style Ty /lint-fix, end with @Chef",
    left: ["Remove /style", "Remove /style", "Remove /style", "Remove /style", "Remove /lint-fix", "Remove @Chef"], sent: false,
  });
  assert.ok(off < 1, `A letter is ${off}px off`);
});

test("a permission can't be given before its command was in view", { skip }, async () => {
  const { start, end } = await run({ open: { asks: 40 }, steps: [], width: 400 });
  assert.deepEqual(start, { command: false, allow: false });
  assert.deepEqual(end, { command: true, allow: true });
});

test("a bot's panel leaves room to answer next to it at the window's usual size", { skip }, async () => {
  assert.equal((await run({ open: { asks: 1, panel: "rules" }, steps: [], width: 1040 })).usable, true);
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
  test(`App settings and bot tabs stay separate at ${width}px`, { skip }, async () => {
    const steps = [width === 400 ? "header .gear" : 'nav button[aria-label="Settings"]'];
    const app = await run({ steps, width });
    assert.equal(app.appPage, true);
    assert.deepEqual(app.tabs, []);
    assert.ok(app.headings.includes("Voice input"));
    assert.equal(app.overflow, false);
    steps.push('.app-settings [aria-label="Close Settings"]', 'button[aria-label="Bot settings"]');
    for (const [name, heading] of [["Bot Profile", "Identity"], ["Vault", "Secrets"]]) {
      if (name === "Vault") steps.push('.settings-tabs input[value="vault"]');
      const result = await run({ steps, width });
      assert.deepEqual(result.tabs, ["Bot Profile", "Vault", "Rules", "Rounds"]);
      assert.equal(result.appPage, false);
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

test("pasted Markdown fits chat and the reader while preserving the original text", { skip }, async () => {
  for (const width of [375, 640, 1050]) {
    assert.deepEqual(await run({ open: "markdown", steps: [], width }), {
      preview: true, expanded: true, unchanged: true, copied: true, closed: true, plain: "hello  there\nhi",
      formatted: { fits: true, title: "Weekly plan", tasks: ["Completed", "Incomplete"], tag: "@Chef", alignment: "right", embeds: 0 },
    });
  }
});

test("chat identifies handoffs, thread updates and round outcomes", { skip }, async () => {
  const [a, b] = view.bots.map((bot) => bot.name);
  const seen = await run({ open: "handoffs", steps: [".recipient"] });
  assert.deepEqual(seen, {
    sent: `${a} sent to ${b}`, expanded: "Check the report",
    incoming: `${b} sent to ${a}`, message: "All **done**",
    report: "Round complete", failed: "Round failed", thread: `${b} Thread update`,
  });
});

test("an empty chat shows only its bot’s running rounds and live steps", { skip }, async () => {
  for (const reduced of [false, true]) {
    const seen = await run({ open: "running-rounds", reduced, steps: [".tool-activity button"] });
    const owner = `${view.bots[1].name} Running round`;
    assert.deepEqual(seen.rows, [[owner, "Morning news", null], [owner, "Check disk", "Command"]]);
    assert.deepEqual(seen.moving, [!reduced, !reduced, !reduced]);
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

test("a chat at rest shows the same work as the sidebar for a turn it didn't start", { skip }, async () => {
  for (const reduced of [false, true]) {
    const work = { working: ["Editing files", "Editing files"], typing: ["Typing…", "Typing"], speaking: ["Speaking…", "Speaking"] };
    for (const [live, [label, sidebar]] of Object.entries(work)) {
      const seen = await run({ open: { live, background: true }, reduced, steps: [".tool-activity button"] });
      assert.deepEqual([seen.label, seen.sidebar, seen.moving, seen.sweep], [label, sidebar, !reduced, !reduced]);
      assert.equal(seen.header, live === "working" ? "Editing files" : undefined);
      assert.deepEqual([seen.chatAnimationsOutsideRow, seen.controls], [0, []]);
    }
  }
  const idle = await run({ open: { live: "working", background: true, done: true }, steps: [".tool-activity button"] });
  assert.deepEqual([idle.label, idle.sidebar, idle.header, idle.moving], [undefined, undefined, undefined, false]);
  const empty = await run({ open: { live: "working", background: true, empty: true }, steps: [] });
  assert.deepEqual([empty.greeting, empty.label], ["Editing files", undefined]);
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

test("a task can be scheduled on a local runner while T3 Code runs the chats", { skip }, async () => {
  const editor = await run({ open: "roundAdd", runner: "t3Code", steps: [] });
  assert.match(editor, /Run with\s+Choose what runs this task\s+Claude Code\s+Codex\s+Antigravity/);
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

for (const [kind, hour, minute, period, shown, minutes, schedule] of [
  ["daily", "12", null, "AM", "Daily at 12:00 AM", 1440, { kind: "daily", hour: 0, minute: 0 }],
  ["daily", "12", "45", "PM", "Daily at 12:45 PM", 1440, { kind: "daily", hour: 12, minute: 45 }],
  ["hourly", null, "17", null, "Every hour at :17", 60, { kind: "hourly", minute: 17 }],
  ["weekly", "08", null, "AM", "Sunday at 8:00 AM", 10080, { kind: "weekly", weekday: "Sunday", hour: 8, minute: 0 }],
  ["interval", null, null, null, "Up to 24 runs per day", 60, null],
]) {
  test(`edit a legacy Sunday Round to use ${kind} scheduling, ${shown}`, { skip }, async () => {
    const result = await run({ open: { permissions: "roundEdit" }, width: 400,
      steps: ["search", "schedule", kind, hour, minute, period] });
    assert.deepEqual(result, { shown, overflow: false, minutes, schedule });
  });
}

test("editing a Round toggles separate thread and preserves existing access and vault", { skip }, async () => {
  assert.deepEqual(await run({ open: { permissions: "roundEdit", request: "keep" }, width: 400 }), {
    cadence: "Sunday at 9:00 AM", overflow: false, consent: "Codex", runIn: "thread", vault: "feed",
    access: { computer: "neverAllow", folder: null, publish: false, skipApproval: false, mode: "bot", webSearch: true, allowSubagents: false, resume: false, retries: 0 },
  });
});

test("a Round keeps its own runner while the chats use another", { skip }, async () => {
  const { enabled, warning } = await run({ open: { permissions: "rounds" }, steps: ["changedRunner"] });
  assert.deepEqual({ enabled, warning }, { enabled: true, warning: null });
  const edited = await run({ open: { permissions: "roundEdit" }, steps: ["changedRunner"], width: 400 });
  assert.deepEqual([edited.consent, edited.access.webSearch, edited.overflow], ["Codex", true, false]);
});

test("Settings offers all command modes and sends the selected default", { skip }, async () => {
  assert.deepEqual(await run({ open: { permissions: "settings" } }), {
    options: ["Full access", "Workspace only", "Auto", "Auto-accept edits", "Supervised", "Read-only"],
    action: { name: "chooseComputer", data: { computer: "fullAccess" } },
  });
});

test("task history starts closed and opens to the latest failure, steps and earlier checkpoints", { skip }, async () => {
  const { initial, problems, text } = await run({ open: { permissions: "rounds" } });
  assert.deepEqual(initial, [false, false]);
  assert.deepEqual(problems, ["Missing folder", "Permission denied", "Command exited with code 1", "Command timed out", "Notebook failed",
    "Reported coverage: 2/3 verified, 1 blocked, 0 pending."]);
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
