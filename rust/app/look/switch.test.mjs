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
const types = { ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml" };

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

/** Runs in the page: stands in for Rust with everything the plugins do, as in `plugins.mjs`. Sign-ins take 200 ms. With
 * `homes` it does the same for homes and devices, as in `homes.mjs`. `state.breaks` is why every act fails, for as long as it's set. */
function pretendPlugins({ seed, standIn, outlookCards }, devices, { plugins: how, cards, page, longNames, homes, account, isFirst, isDeaf, isTwin, standing, livesOn }) {
  const heard = {}, calls = [], went = [], { view } = window.demo, views = {};
  const state = seed(view, how);
  let isWaiting = false;
  if (isDeaf) Object.assign(view, { hasMicrophone: false, hasHotkey: false, canDictate: false });
  if (isFirst) views.full = devices.firstStart(view);
  Object.assign(view.bots[0], livesOn && { livesOn, rounds: [{ id: "news", name: "Morning news", source: "usage", minutes: 60, next: 0, runs: [], history: [], result: "", failures: 0 }] });
  if (longNames) view.bots[1].name = "Chef-in-the-big-kitchen-".repeat(5);
  if (cards) {
    view.mail.cards = outlookCards(view.current).filter((it) => cards.includes(it.id));
    if (cards.includes("long")) view.mail.cards.push({ ...outlookCards(view.current).at(-1), id: "long" });
    for (const it of view.mail.cards) if (it.id === "long") it.note.notes = "Another line.\n".repeat(60);
  }
  const tell = (name, payload) => heard[name]?.forEach((it) => it({ payload: structuredClone(payload) }));
  /** The home in use, whose bots all of it goes to. The view says it too, and the page has to say it back. */
  const inUse = () => state.homes?.current ?? "this";
  const shown = () => isWaiting ? null : { ...view, at: inUse() };
  const app = standIn(state, { wait: 200, changed: (what) => tell(what, what === "view" ? shown() : state.elevenlabs) });
  if (homes) {
    state.homes = devices.seedHomes(homes, account);
    if (longNames) for (const it of [...state.homes.list, ...state.homes.account?.homes ?? []]) it.name = "Computer-in-the-big-kitchen-".repeat(3);
    if (standing) Object.assign(state.homes.list.find(({ id }) => id === state.homes.current), { standing, invite: null, devices: null });
    if (state.homes.current !== "this") views.at = state.homes.current;
    // The first bot has the same id on every computer.
    if (isTwin) views.this = { ...structuredClone(view), lines: [], draft: { ...view.draft, text: "Written here" } };
    const others = devices.standInHomes(state, { wait: 200, changed: () => tell("homes", state.homes), moved(id) {
      isWaiting = id === null;
      devices.showHome(view, id, views);
      tell("view", shown());
    } });
    Object.assign(app.commands, others.commands);
    state.others = others;
  }
  const listen = async (name, then) => {
    (heard[name] ??= new Set()).add(then);
    return () => heard[name].delete(then);
  };
  window.initialPanel = page;
  const isForBots = (command) => !(command in (state.others?.commands ?? {}))
    && !["homes", "show_sidebar", "elevenlabs_settings", "set_elevenlabs", "forget_elevenlabs", "open_link", "copy", "check_update", "report", "close_bar"].includes(command);
  window.app = { state, calls, went, show(changes) {
    Object.assign(state.view, changes);
    tell("view", shown());
  } };
  window.__TAURI__ = {
    core: { convertFileSrc: (path) => path, async invoke(command, { at, ...args } = {}) {
      if (command === "view") return structuredClone(shown());
      if (command === "update_state") return { stage: "idle" };
      if (isForBots(command)) {
        went.push({ to: inUse(), at, what: args.act?.do ?? command });
        if (at !== inUse()) throw "You just went to other bots. Try again.";
      }
      if (command === "act") {
        calls.push(args.act);
        if (state.breaks) throw state.breaks;
        if (state.hangs === args.act.do) return new Promise(() => {});
        app.act(args.act);
        return tell("view", shown());
      }
      if (state.breaks && ["pick_icon", "pick_images", "usage"].includes(command)) throw state.breaks;
      if (!["homes", "show_sidebar", "elevenlabs_settings", "notion_connections"].includes(command)) calls.push({ ask: command, ...args });
      try {
        return structuredClone(await app.commands[command]?.(args) ?? null);
      } finally {
        tell("view", shown());
      }
    } },
    event: { listen }, app: { getVersion: async () => "1" }, window: { getCurrentWindow: () => ({ listen, isMaximized: async () => false }) },
  };
}

/** Runs in the page: does what a user does, one step after another. A step is the name of what they click, or
 * `{ type: [name, text] }`, `{ see: text }` to wait for it, `{ ends }` for how the next sign-in goes, `{ press: key }`,
 * `{ search: text }` in the palette, `{ enter: name }` for the same with the keyboard, `{ double: name }` for only the second half of a double click, `{ toggle }` for the
 * switch of a bot, `{ breaks: why }` to have everything they do fail from now on, `{ hangs: what }` to have this act never get an answer, `{ scroll }`, `{ standing }` for how the home in use can be reached, or the `home` with this id, `{ behind: id }` to
 * go to another home that the page hears of later, `{ arrive }` for another device that
 * uses the code, `{ knock }` for one that asks to join, `{ offer: link }` for a link to join with that a website opens, `{ write }` for a message, `{ labels: name }` for everything to press or set, or `{ read: name }` to keep what's there. */
function walk(steps) {
  const pause = (time) => new Promise((done) => setTimeout(done, time));
  const top = () => [...document.querySelectorAll("dialog[open]")].at(-1) ?? document.body;
  const words = (it) => (it.getAttribute?.("aria-label") ?? it.innerText ?? "").replace(/\s+/g, " ").trim();
  const text = () => top().innerText.replace(/\s+/g, " ").trim();
  const until = async (find, what) => {
    for (let i = 0; i < 60; i++) {
      const found = find();
      if (found) return found;
      await pause(50);
    }
    throw new Error(`No ${what} in: ${text()}`);
  };
  const control = (name) => until(() => {
    const all = [...top().querySelectorAll("button, summary, label, [role=switch]")].filter((it) => it.getClientRects().length && !it.disabled && !it.closest("[inert]"));
    return all.find((it) => words(it) === name) ?? all.find((it) => words(it).startsWith(name));
  }, name);
  /** Nothing may be cut off at the side. */
  const tooWide = () => [...[document.querySelector(".scroll"), document.querySelector(".mail"), ...document.querySelectorAll("dialog[open], .env-meta, .option")].filter((it) => it && it.scrollWidth > it.clientWidth),
    ...[...top().querySelectorAll("button, input")].filter((it) => it.getClientRects().length && it.getBoundingClientRect().right > innerWidth)]
    .map((it) => `${it.className} ${words(it)}`.slice(0, 60) + ` ends at ${Math.round(it.getBoundingClientRect().right)} of ${innerWidth}`);
  (async () => {
    const kept = {}, overflows = [], { calls, went, state } = window.app;
    await until(() => document.querySelector(".window"), "window");
    for (const step of steps) {
      if (typeof step === "string") (await control(step)).click();
      else if (step.enter) {
        const button = await control(step.enter);
        button.focus();
        button.click();
      } else if (step.type) {
        const field = await until(() => top().querySelector(`:is([name="${step.type[0]}"], [aria-label="${step.type[0]}"])`), step.type[0]);
        field.focus();
        field.value = step.type[1];
        field.dispatchEvent(new Event("input", { bubbles: true }));
      } else if (step.search) {
        await pause(100);
        document.execCommand("insertText", false, step.search);
        await pause(100);
      } else if (step.see) await until(() => text().includes(step.see), step.see);
      else if (step.ends) state.next = step.ends;
      else if ("breaks" in step) state.breaks = step.breaks;
      else if ("hangs" in step) state.hangs = step.hangs;
      else if (step.press) document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: step.press, bubbles: true, cancelable: true }));
      else if (step.double) (await control(step.double)).dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 2 }));
      else if (step.toggle) document.querySelector(`.plugins [role="switch"][aria-label="${step.toggle}"]`).click();
      else if (step.scroll) {
        const place = document.querySelector(step.scroll);
        place.scrollTop = 99999;
        // The browser tells with the next frame, which can take forever without a screen.
        place.dispatchEvent(new Event("scroll"));
      }
      else if (step.standing) state.others.stand(step.standing, step.home);
      else if (step.behind) state.homes.current = step.behind;
      else if (step.view) window.app.show(step.view);
      else if (step.arrive) state.others.arrive();
      else if (step.knock) state.others.knock();
      else if (step.offer) state.others.offer(step.offer);
      else if (step.labels) kept[step.labels] = [...document.querySelectorAll("button, input, h3, .row, .hint")].filter((it) => it.checkVisibility()).map((it) => `${words(it)} ${it.innerText}`).join(" | ").replace(/\s+/g, " ");
      else if (step.write) {
        // Beside a panel it can't be typed in until the page has measured that both fit.
        const field = await until(() => {
          const it = document.querySelector('[aria-label="Message"]');
          it?.focus();
          return document.activeElement === it && it;
        }, "message box to type in");
        field.select();
        document.execCommand("insertText", false, step.write);
      }
      else if (step.wait) await pause(step.wait);
      else if (step.read) kept[step.read] = { text: text(), focus: document.activeElement === document.body ? "nowhere" : words(document.activeElement) || document.activeElement.name,
        fields: Object.fromEntries([...top().querySelectorAll("textarea[aria-label], input:is([name], [aria-label]):not([type=radio], [type=checkbox])")].map((it) => [it.name || words(it), it.value])),
        on: [...top().querySelectorAll("[role=switch]:checked")].map(words),
        disabled: [...top().querySelectorAll("button:disabled")].map(words), calls: calls.length };
      await pause(60);
      // A panel that's still coming in is off to the side, and without a screen it can stay there. A spinner has no end.
      for (const it of document.getAnimations()) if (it.effect.getComputedTiming().endTime < Infinity) it.finish();
      overflows.push(...tooWide());
    }
    return { ...kept, end: text(), focus: words(document.activeElement), overflows, calls, went, open: !!document.querySelector("dialog[open]") };
  })().catch((error) => ({ error: error.message }))
    .then((result) => document.body.append(Object.assign(document.createElement("output"), { id: "result", textContent: JSON.stringify(result) })));
}

/** Runs in the page: does `steps` one after another, each once its selector is there, and writes down what it saw. */
function drive(steps) {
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
      press("Enter");
      await settle();
      return { switches, closed: !document.querySelector("dialog"), draft: field.value };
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
      if (steps[0] === "mention") {
        type("Hey @Pot");
        await wait("#tags");
        await settle();
        return [...document.querySelectorAll("#tags strong")].map((row) => row.textContent);
      }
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
      if (steps[0] === "guided") {
        type("Every Sunday, run /pot");
        await wait('#skills [aria-selected="true"]');
        press("Tab");
        await wait(".suggestion-next");
        press("Tab");
        await wait('[aria-label="Projects"] [aria-selected="true"]');
        press("Enter");
        return { text: field.value, sent: actions.includes("submit") };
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
      if (steps[0] === "notion") {
        const offered = async (text) => {
          show(`${text}|`);
          await isOpen();
          return options();
        };
        const seen = { start: await offered("/"), later: await offered("Check /"), weekly: await offered("Every Sunday, run /") };
        // Only its name counts, or "/pr" would find "approve" and Enter wouldn't send.
        seen.described = await offered("/pr");
        window.demo.skills = [{ name: "notion", description: "An installed skill" }, { name: "style", description: "Run lint checks" }];
        await offered("/");
        await wait('#skills [title="Run lint checks"]');
        seen.installed = options();
        window.demo.skills = [];
        await offered("/not");
        // The list of skills is read again every second.
        await wait('#skills button:only-child[aria-selected="true"]');
        press("Tab");
        await settle();
        return { ...seen, picked: field.value, chips: removable(), sent: actions.includes("submit") };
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
    if (window.demo.open === "roundAdd") {
      return (await wait(".round-editor")).innerText;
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
    if (url.pathname === "/narrow.html") {
      // No window of a browser gets this narrow, but a frame in it does. What the page in it found comes out at the end.
      response.setHeader("content-type", "text/html");
      return response.end(`<!doctype html><body style="margin:0"><iframe style="border:0;width:${Number(url.searchParams.get("width"))}px;height:700px"></iframe><script>
        const frame = document.querySelector("iframe");
        frame.src = "/test.html" + location.search;
        frame.focus();
        const look = setInterval(() => {
          const result = frame.contentDocument?.getElementById("result");
          if (!result) return;
          clearInterval(look);
          document.body.append(document.importNode(result, true));
        }, 50);
      </script>`);
    }
    if (url.pathname === "/test.html") {
      const { open, steps, runner } = JSON.parse(url.searchParams.get("case"));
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
      if (open === "history") {
        demo.name = open;
        demo.view = structuredClone(view);
        const bot = demo.view.bots.find((bot) => bot.id === view.current);
        bot.thread = "current";
        bot.archivedChats = [{ thread: "older", title: "Dashboard review" }];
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
      response.setHeader("content-type", "text/html");
      if (open?.plugins) return response.end(`<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
        <script>window.demo = ${JSON.stringify({ view })}</script>
        <script type="module">import * as rust from "./look/plugins.mjs"; import * as devices from "./look/homes.mjs"; (${pretendPlugins})(rust, devices, ${JSON.stringify(open)})</script>
        <link rel="stylesheet" href="style.css"><script type="module" src="main.js"></script>
        <script type="module">(${walk})(${JSON.stringify(steps)})</script>`);
      return response.end(`<!doctype html><html lang="en"><meta charset="utf-8">
        <script>window.demo = ${JSON.stringify({ view, open: open?.live || open?.asks || open?.broken ? null : open, ...demo })}</script>
        ${["importBot", "choosing"].includes(open) ? `<script>(${pretendApp})()</script>` : ""}
        <link rel="stylesheet" href="style.css"><script type="module" src="main.js"></script>
        <script type="module">(${drive})(${JSON.stringify(steps)})</script>`);
    }
    const file = ["/look/plugins.mjs", "/look/homes.mjs"].includes(url.pathname) ? join(ui, "..", url.pathname) : join(ui, url.pathname);
    if (!file.startsWith(join(ui, "..")) || !existsSync(file)) return response.writeHead(404).end();
    response.setHeader("content-type", types[extname(file)] ?? "application/octet-stream");
    response.end(readFileSync(file));
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  address = `http://127.0.0.1:${server.address().port}`;
});
after(() => server.close());

/** Opens the window with `open` showing, clicks each of `steps` in turn and says what shows then. */
async function run({ open = null, steps, width = 900, runner, reduced = false }, isAgain = false) {
  const url = `${address}/${width < 500 ? "narrow" : "test"}.html?width=${width}&case=${encodeURIComponent(JSON.stringify({ open, steps, runner }))}`;
  // A profile of its own, or a browser that's already open would take the page and this one would quit at once.
  const profile = mkdtempSync(join(tmpdir(), "guccibot-pages-"));
  const { stdout, stderr } = await new Promise((done) => execFile(browser, ["--headless=new", "--disable-gpu",
    // On Windows the size includes the window's borders.
    "--no-first-run", "--no-sandbox", `--user-data-dir=${profile}`, `--window-size=${width + (process.platform === "win32" ? 16 : 0)},700`,
    ...(reduced ? ["--force-prefers-reduced-motion"] : []),
    "--virtual-time-budget=8000", "--dump-dom", url], { timeout: 30000 }, (_, stdout, stderr) => done({ stdout, stderr })));
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  const found = /<output id="result">(.*?)<\/output>/s.exec(stdout);
  // Now and then the browser itself stops before the page is done. A page that never ends does so again.
  if (!found && !isAgain) return run({ open, steps, width, runner, reduced }, true);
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
  assert.deepEqual((await run({ open: { broken: { ...claude, hasT3Code: true } } })).buttons, ["Use T3 Code", "Try Again"]);
  const undecided = await run({ open: { broken: { isUndecided: true, hasT3Code: false } } });
  assert.deepEqual([undecided.buttons, undecided.chosen], [["Try Again"], "Not chosen yet"]);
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

test("Potato's own chat offers @Potato", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["mention"] }), ["Potato"]);
});

test("the command palette switches bots once without changing the draft", { skip }, async () => {
  const chef = view.bots.find((bot) => bot.name === "Chef");
  assert.deepEqual(await run({ steps: ["palette", "Chef"], width: 460 }),
    { switches: [chef.id], closed: true, draft: "Unsent draft" });
});

test("chips remove only the chosen token and support Undo", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["chips"] }), {
    withoutBot: "/poteto-mode check", restored: "/poteto-mode @Chef check", withoutSkill: "@Chef check", sent: false,
  });
});

test("Tab after a weekly skill offers local projects without sending", { skip }, async () => {
  const { text, sent } = await run({ open: "skills", steps: ["guided"] });
  assert.equal(text, "Every Sunday, run /poteto-mode on @GucciBot ");
  assert.equal(sent, false);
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

test("the slash menu offers /notion at the start of a message", { skip }, async () => {
  assert.deepEqual(await run({ open: "skills", steps: ["notion"] }), {
    start: ["/poteto-mode", "/notion"], later: ["/poteto-mode"], weekly: ["/poteto-mode"],
    described: [], installed: ["/style", "/notion"], picked: "/notion ", chips: ["Remove /notion"], sent: false,
  });
});

test("the slash menu has /notion for the bots of another home too, which asks Notion itself", { skip }, async () => {
  const it = await visit([{ see: "The dashboard tests are running" }, { write: "/" }, { see: "/notion" }], { page: null, homes: "elsewhere" });
  assert.match(it.end, /Plugins \/notion Find and read pages, and change them once you approve\./);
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

test("the sidebar shows the picked bot's chat over Rules", { skip }, async () => {
  assert.deepEqual(await run({ open: "rules", steps: [other] }), chat);
});

test("the sidebar shows the picked bot's chat over Settings opened from Rules", { skip }, async () => {
  assert.deepEqual(await run({ open: "rules", steps: ['nav button[aria-label="Settings"]', other] }), chat);
});

test("the bot menu of a narrow window shows the picked bot's chat over Rules", { skip }, async () => {
  assert.deepEqual(await run({ open: "rules", steps: ["button.picker", ".bot-menu button:not([aria-current]):not(.new)"], width: 500 }), chat);
});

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

/** Walks through the pages with everything the plugins do behind them, and nothing cut off at the side. */
async function visit(steps, { plugins = "nothing", page = "plugins", width = 900, cards, longNames, ...more } = {}) {
  const result = await run({ open: { plugins, page, cards, longNames, ...more }, steps, width });
  assert.deepEqual(result.overflows, []);
  return result;
}
const acts = ({ calls }) => calls.filter((it) => it.do).map(({ do: name, ...more }) => [name, more]);
const [potato, chef] = view.bots.map((bot) => bot.id);

for (const [from, page, width, steps] of [
  ["the sidebar", null, 900, ["Plugins"]],
  ["App settings", "settings", 900, ["Open Plugins"]],
  ["Settings in a narrow window", null, 400, ["Settings", "Open Plugins"]],
  ["one bot's profile", "profile", 1240, ["Manage Notion", "All plugins"]],
]) {
  test(`Plugins opens from ${from}, and Escape closes it`, { skip }, async () => {
    const { here, end, focus } = await visit([...steps, { read: "here" }, { press: "Escape" }], { page, width });
    assert.match(here.text, /Plugins What your bots can use outside GucciBot\./);
    for (const name of ["T3 Code", "Notion", "Gmail", "Outlook", "ElevenLabs"]) assert.ok(here.text.includes(name), name);
    assert.doesNotMatch(end, /What your bots can use outside GucciBot/);
    assert.equal(focus, "Message");
  });
}

test("the command palette finds Plugins by what they are, such as Gmail", { skip }, async () => {
  const { end } = await visit(["Command palette", { search: "gmail" }, { press: "Enter" }], { page: null });
  assert.match(end, /What your bots can use outside GucciBot/);
});

test("Outlook connects step by step, says what's wrong with an ID, and asks for one only once", { skip }, async () => {
  const id = "1b2c3d4e-5f60-7a8b-9c0d-1e2f3a4b5c6d";
  const it = await visit(["Connect Outlook", { read: "register" }, "Open Microsoft Entra", { read: "opened" }, "Next", { type: ["client", "not an id"] }, { read: "wrong" },
    { type: ["client", ` ${id} `] }, "Next", { read: "access" }, { ends: "refuse" }, "Sign in with Microsoft", { read: "waiting" }, { see: "Microsoft refused" }, { read: "refused" },
    "Sign in with Microsoft", { see: "Outlook is connected" }, { read: "done" }, "Manage", "Disconnect", { read: "sure" }, "Disconnect", "Connect", { read: "again" }]);
  assert.match(it.register.text, /Step 1 of 4 Register an app at Microsoft .*GucciBot.*http:\/\/localhost/);
  assert.equal(it.register.focus, "Open Microsoft Entra");
  assert.equal(it.opened.focus, "Next");
  assert.match(it.wrong.text, /That isn’t an ID/);
  assert.deepEqual(it.wrong.disabled, ["Next"]);
  assert.match(it.access.text, /Step 3 of 4 What may bots do\?/);
  assert.match(it.waiting.text, /Step 4 of 4 Finish in your browser/);
  assert.match(it.refused.text, /Step 3 of 4/);
  assert.match(it.done.text, /signed in as you@outlook\.com.*Try: “What’s on my calendar/);
  assert.match(it.sure.text, /can’t look in Outlook any more.*stay as they are/);
  assert.match(it.again.text, /Step 1 of 2 What may bots do\?/);
  assert.deepEqual(acts(it), [["connectOutlook", { client: id, access: "read" }], ["connectOutlook", { client: id, access: "read" }], ["disconnectMail", { service: "outlook" }]]);
});

test("Gmail shows one Google page at a time, takes a file again until Google knows it, and closing keeps the sign-in", { skip }, async () => {
  const it = await visit(["Connect Gmail", { read: "first" }, "Open Google Cloud", "Next", "Open Gmail API", "Next", "Open Google Auth", "Next", "Open Audience", "Next", "Open Clients", "Next",
    { ends: "close" }, "Choose file", { wait: 300 }, { read: "closed" }, { ends: "fail" }, "Choose file", { see: "took too long" }, { read: "failed" },
    { ends: "hold" }, "Choose file", { see: "Finish in your browser" }, "Close", { read: "card" }, "Cancel Gmail", "Connect Gmail", { ends: "decline" }, "Choose file", { see: "didn't let" }, { read: "declined" },
    "Sign in", { see: "Gmail is connected" }, "Manage", "Disconnect", { read: "sure" }, "Disconnect", "Connect", { read: "again" }], { width: 400 });
  assert.match(it.first.text, /Step 1 of 7 Make a Google project/);
  assert.match(it.closed.text, /Step 6 of 7 Choose the file/);
  assert.match(it.failed.text, /Step 6 of 7.*Choose file…$/);
  assert.match(it.declined.text, /Sign in with Google GucciBot still knows your Google client/);
  assert.match(it.sure.text, /you need your client file from Google/);
  assert.match(it.again.text, /Step 1 of 7/);
  assert.match(it.card.text, /Finish signing in with Google in your browser\. Show steps Cancel/);
  assert.deepEqual(it.calls.filter((call) => call.ask === "open_link").length, 5);
  assert.deepEqual(acts(it), [["cancelMail", { service: "gmail" }], ["reconnectMail", { service: "gmail" }], ["disconnectMail", { service: "gmail" }]]);
});

test("Notion checks a token where it's pasted, connects another bot in the browser, and disconnects one at a time", { skip }, async () => {
  const it = await visit(["Connect Notion", { read: "which" }, "Next", "Next", { ends: "refuse" }, { type: ["token", "ntn_wrong"] }, { enter: "Connect" }, { read: "checking" }, { see: "doesn’t accept this token" }, { read: "wrong" },
    { type: ["token", "ntn_right"] }, "Connect", { see: "Notion is connected" }, { read: "done" }, "Manage",
    "Connect…", "Whole Notion", "Sign in with Notion", { read: "waiting" }, { see: "Notion is connected" }, "Done", { read: "both" }, "Disconnect…", { read: "sure" }, "Disconnect", { see: "Potato Off" }], { width: 400 });
  assert.match(it.which.text, /Step 1 of 3 Which bot is it for\?/);
  assert.deepEqual([it.checking.focus, it.wrong.focus], ["Connect Notion", "token"]);
  assert.match(it.done.text, /Potato can read the pages you picked in Acme\..*Try: “Find the launch plan/);
  assert.match(it.waiting.text, /Connect Notion for Chef Step 2 of 2 Finish in your browser/);
  assert.match(it.both.text, /Potato Selected pages · Acme.*Chef Whole Notion · Acme/);
  assert.match(it.sure.text, /Disconnect Notion for Potato\?.*other bots keep their own connections/);
  assert.deepEqual(it.calls.filter((call) => call.ask === "notion_connect").map(({ bot, mode, token }) => [bot, mode, token]),
    [[potato, "selected", "ntn_wrong"], [potato, "selected", "ntn_right"], [chef, "whole", null], [potato, "off", null]]);
});

test("T3 Code connects with a code from the terminal, and disconnects", { skip }, async () => {
  const it = await visit(["Connect T3 Code", { read: "code" }, { ends: "hold" }, "Open T3 Code", { read: "waiting" }, "Cancel", { ends: "refuse" }, "Open T3 Code", { see: "Pick Full access when it asks" },
    "Try again", { see: "T3 Code is connected" }, "Manage", "Disconnect", { read: "sure" }, "Disconnect", { see: "Connect…" }]);
  assert.match(it.code.text, /Step 1 of 2 Get a sign-in code.*t3 auth pairing create --ttl 5m/);
  assert.match(it.waiting.text, /Step 2 of 2 Finish in your browser.*Full access/);
  assert.match(it.sure.text, /Your threads and bots stay/);
  assert.deepEqual(acts(it).map(([name]) => name), ["connect", "cancelConnect", "connect", "connect", "disconnectT3"]);
});

test("a copy of a bot says where the real one lives, and leaves its rounds alone", { skip }, async () => {
  const it = await visit([{ read: "chat" }, "Bot settings", "Rounds", { read: "rounds" }, { press: "Escape" }, "Devices", { see: "Your bots and chats live on one computer" }], { page: null, homes: "devices", livesOn: "Cameron’s Mac", width: 400 });
  assert.match(it.chat.text, /This is a copy of Potato Potato’s own chat and rounds are on Cameron’s Mac\. To use them here, join that computer under Settings → Devices\./);
  assert.match(it.rounds.text, /Potato’s rounds run on Cameron’s Mac/);
  assert.doesNotMatch(it.rounds.text, /Run Now|Add Round|Next/);
});

test("ElevenLabs keeps a key out of the voice field, saves, turns off and forgets the key", { skip }, async () => {
  const it = await visit(["Connect ElevenLabs", { type: ["voice", "sk_secret"] }, { read: "mixed" }, { type: ["voice", "21m00Tcm4TlvDq8ikWAM"] }, "Next", { ends: "fail" }, { type: ["key", "sk_secret"] }, "Save", { see: "secure storage" },
    "Save", { see: "ElevenLabs is on" }, "Test voice", "Done", "Manage ElevenLabs", "Use ElevenLabs", { wait: 200 }, "All plugins", { see: "Turned off" }, "Turn on ElevenLabs", { see: "Voice 21m00" }, "Manage ElevenLabs", "Forget key", "Forget key", { see: "Connect…" }], { width: 400 });
  assert.match(it.mixed.text, /That’s an API key/);
  assert.deepEqual(it.mixed.disabled, ["Next"]);
  assert.deepEqual(it.calls.filter((call) => call.ask).map(({ ask, enabled }) => [ask, enabled]),
    [["set_elevenlabs", true], ["set_elevenlabs", true], ["set_elevenlabs", false], ["set_elevenlabs", true], ["forget_elevenlabs", undefined]]);
});

test("a plugin with trouble says why, and Reconnect asks for nothing it already has", { skip }, async () => {
  const it = await visit([{ see: "usage limit" }, { read: "list" }, "Reconnect Gmail", { see: "you@example.com" }, "Reconnect Outlook", { see: "you@outlook.com" }, "Reconnect Notion", { see: "Couldn’t read this connection" },
    "Manage Notion", "Forget connection", { read: "forget" }, "Forget", { see: "Chef Off" }, "All plugins", "Try again ElevenLabs", { see: "Voice 21m00" }], { plugins: "broken", width: 400 });
  assert.match(it.list.text, /T3 Code isn’t running on this PC.*Potato: Notion ended this sign-in.*Google ended this sign-in.*Microsoft couldn’t be reached.*usage limit/);
  assert.match(it.forget.text, /Forget Chef’s Notion connection\?.*may still have gone through/);
  assert.deepEqual(acts(it), [["reconnectMail", { service: "gmail" }], ["reconnectMail", { service: "outlook" }]]);
});

test("each bot has its own switch for Gmail, and Outlook asks Microsoft again only for more", { skip }, async () => {
  const mail = await visit([{ toggle: "Potato" }, { toggle: "Chef" }, "All plugins", "Manage Outlook", "Read, and send", { see: "Finish signing in" }, { wait: 300 }, "Read mail and calendar", { wait: 100 }], { plugins: "connected", page: "plugins:gmail" });
  assert.deepEqual(acts(mail), [["letBotUseMail", { service: "gmail", bot: potato, on: false }], ["letBotUseMail", { service: "gmail", bot: chef, on: true }],
    ["chooseMailAccess", { service: "outlook", access: "write" }], ["chooseMailAccess", { service: "outlook", access: "read" }]]);
  const { end } = await visit([{ see: "Gmail Allowed" }], { plugins: "connected", page: "profile", width: 1240 });
  assert.match(end, /Notion Whole Notion Manage Gmail Allowed Manage Outlook Allowed Manage/);
  const broken = await visit([{ see: "Gmail" }], { plugins: "broken", page: "profile", width: 1240 });
  assert.match(broken.end, /Gmail Needs a look Manage Outlook Needs a look Manage/);
});

test("an event is added once, by a real click, after it settled", { skip }, async () => {
  const it = await visit([{ read: "early" }, { wait: 800 }, { double: "Add" }, { read: "double" }, "Add", { see: "Added to your calendar" }], { plugins: "connected", page: null, cards: ["answer", "event"] });
  assert.ok(it.early.disabled.includes("Add"));
  assert.match(it.double.text, /From Outlook You have two things on Friday\..*1 email read 3 events read.*Add this to your calendar\? Title Project review with Anna.*Where Meeting room 2 Guests anna@example\.com/);
  assert.equal(it.double.calls, 0);
  assert.deepEqual(acts(it), [["addEvent", { id: "event" }]]);
});

test("an event can't be added before all of its notes were on the screen", { skip }, async () => {
  const it = await visit([{ wait: 900 }, { read: "unseen" }, { scroll: ".mail pre" }, { wait: 100 }, { scroll: ".mail" }, { wait: 200 }, "Add", { see: "Added" }], { plugins: "connected", page: null, cards: ["long"], width: 400 });
  assert.match(it.unseen.text, /Scroll through all of it to add/);
  assert.ok(it.unseen.disabled.includes("Add"));
  assert.equal(it.calls.length, 1);
});

for (const [page, steps, focus] of [
  ["t3code", [{ enter: "Disconnect" }, { enter: "Disconnect" }], "T3 Code"],
  ["gmail", [{ enter: "Disconnect" }, { enter: "Disconnect" }], "Gmail"],
  ["gmail", [{ enter: "Stop watching Important" }], "Gmail"],
  ["notion", [{ enter: "Disconnect" }, { enter: "Disconnect" }, { see: "Potato Off" }], "Notion"],
  ["elevenlabs", [{ enter: "Forget key" }, { enter: "Forget key" }, { see: "Connect…" }], "ElevenLabs"],
]) {
  test(`${steps[0].enter} on the page of ${focus} leaves the focus on that page`, { skip }, async () => {
    const it = await visit([...steps, { read: "after" }], { plugins: "connected", page: `plugins:${page}` });
    assert.equal(it.after.focus, focus);
  });
}

test("Reconnect and Cancel on a page keep the focus there, and a refused change says why", { skip }, async () => {
  const it = await visit([{ enter: "Reconnect" }, { read: "waiting" }, { enter: "Cancel" }, { read: "cancelled" }, "Reconnect", { see: "Read, and send" }, { wait: 300 },
    { ends: "refuse" }, "Read, and send", { see: "Microsoft refused" }], { plugins: "broken", page: "plugins:outlook" });
  assert.deepEqual([it.waiting.focus, it.cancelled.focus], ["Outlook", "Outlook"]);
  assert.match(it.end, /Microsoft refused the sign-in.*Connected as you@outlook\.com/);
});

test("a card in chat keeps the focus from the click to how it went, and closing it goes back to the message", { skip }, async () => {
  const open = { plugins: "connected", page: null, cards: ["event"] };
  // Its buttons only come back on with a new frame, which can take forever without a screen. So each try is on its own.
  const refused = await visit([{ wait: 800 }, { ends: "refuse" }, { enter: "Add" }, { see: "Event not added" }, { read: "now" }], open);
  assert.equal(refused.now.focus, "Event not added");
  const it = await visit([{ wait: 800 }, { enter: "Add" }, { read: "adding" }, { see: "Added to your calendar" }, { read: "added" }, { enter: "Close: Added" }, { read: "closed" }], open);
  assert.deepEqual([it.adding.focus, it.added.focus, it.closed.focus], ["Adding…", "Added to your calendar", "Message"]);
});

test("T3 Code stays connected when its sign-in can't be removed, and says so", { skip }, async () => {
  const { end } = await visit([{ ends: "fail" }, "Disconnect", "Disconnect", { see: "couldn't remove" }], { plugins: "connected", page: "plugins:t3code" });
  assert.match(end, /T3 Code Connected I couldn't remove the T3 Code sign-in\. Try again\./);
});

test("a wrong address to watch stays there with what to type instead", { skip }, async () => {
  const it = await visit([{ type: ["sender", "anna"] }, { enter: "Add" }, { read: "wrong" }, { type: ["sender", "@Example.org"] }, { enter: "Add" }, { read: "added" }], { plugins: "connected", page: "plugins:gmail", width: 400 });
  assert.match(it.wrong.text, /Type a whole address, such as anna@example\.com, or a domain/);
  assert.deepEqual([it.wrong.fields.sender, it.wrong.focus, it.wrong.calls], ["anna", "Address or domain", 0]);
  assert.doesNotMatch(it.added.text, /Type a whole address/);
  assert.match(it.added.text, /example\.org/);
  assert.equal(it.added.fields.sender, "");
});

test("steps closed halfway go on where they were, with the ID but never a token or key", { skip }, async () => {
  const id = "1b2c3d4e-5f60-7a8b-9c0d-1e2f3a4b5c6d";
  const it = await visit(["Connect Outlook", "I have an app", { type: ["client", id] }, "Close", "Connect Outlook", { read: "outlook" }, { type: ["client", "Xy7~secret"] }, "Close", "Connect Outlook", { read: "secret" },
    { type: ["client", id] }, "Next", "Sign in with Microsoft", { see: "Outlook is connected" }, "Done", "Connect Notion", "Next", "Next", { type: ["token", "ntn_1"] }, "Close", "Connect Notion", { read: "notion" }, "Close",
    "Connect ElevenLabs", { type: ["voice", "abc"] }, "Next", { type: ["key", "sk_1"] }, "Close", "Connect ElevenLabs", { read: "key" }, "Back", { read: "voice" }]);
  assert.match(it.outlook.text, /Step 2 of 4/);
  assert.equal(it.outlook.fields.client, id);
  assert.equal(it.secret.fields.client, "");
  assert.match(it.notion.text, /Step 3 of 3/);
  assert.equal(it.notion.fields.token, "");
  assert.match(it.key.text, /Step 2 of 2/);
  assert.equal(it.key.fields.key, "");
  assert.equal(it.voice.fields.voice, "abc");
});

test("another voice for ElevenLabs doesn't turn on what the user turned off", { skip }, async () => {
  const it = await visit(["Use ElevenLabs", { wait: 200 }, "Change voice or key", { type: ["voice", "abc"] }, "Next", "Save", { see: "still off" }, { read: "saved" }, "Done", { see: "Voice ID abc" }], { plugins: "connected", page: "plugins:elevenlabs" });
  assert.match(it.saved.text, /Change the voice or key.*Turn on ElevenLabs when you want them to speak with the voice abc/);
  assert.doesNotMatch(it.saved.text, /Test voice/);
  assert.deepEqual(it.calls.filter((call) => call.ask).map(({ enabled }) => enabled), [false, false]);
});

test("long names of bots stay in their place", { skip }, async () => {
  for (const width of [400, 700]) await visit(["Connect Notion", { see: "Which bot" }, "Chef-in", "Next", { read: "mode" }, "Next"], { width, longNames: true });
});

// Homes and devices, on the JSON of docs/homes.md.

const asked = ({ calls }) => calls.filter((it) => it.ask).map(({ ask, ...more }) => Object.keys(more).length ? [ask, more] : ask);
const away = { is: "offline", since: "2026-01-04T18:20:00Z" };

test("the first start asks where the bots live, and this computer goes on to the provider", { skip }, async () => {
  const it = await visit([{ see: "Where should your bots live?" }, { read: "where" }, "On this computer", { read: "provider" }, "Back", { read: "back" }, "On this computer", "Start"],
    { page: null, homes: "alone", isFirst: true });
  for (const name of ["On this computer", "On another computer of mine", "On a server"]) assert.ok(it.where.text.includes(name), name);
  assert.match(it.provider.text, /Choose a provider.*Claude Code Ready.*Codex Not installed/);
  assert.equal(it.provider.focus, "Choose a provider");
  assert.equal(it.back.focus, "Where should your bots live?");
  assert.deepEqual(acts(it).filter(([name]) => name === "startWith"), [["startWith", { runner: "claude", model: "claude/default" }]]);
  assert.deepEqual(asked(it), [], "nothing is asked of a home for this");
});

test("the first start joins another computer with its code, and shows its bots", { skip }, async () => {
  const it = await visit(["On another computer", { type: ["joinCode", "7kq4"] }, "Connect", { read: "wrong" }, { ends: "refuse" }, { type: ["joinCode", " 7kq4 m2xp "] }, { read: "tidy" },
    "Connect", { read: "asking" }, { see: "wrong or ran out" }, { read: "refused" }, "Connect", { see: "The soup is on" }, { read: "there" }], { page: null, homes: "alone", isFirst: true, width: 400 });
  assert.match(it.wrong.text, /That isn’t a code\. It has 8 letters and numbers/);
  assert.equal(it.wrong.calls, 0);
  assert.equal(it.tidy.fields.joinCode, "7KQ4-M2XP");
  assert.deepEqual(it.asking.disabled, ["Joining…"]);
  assert.match(it.refused.text, /That code is wrong or ran out\. Get a new one there\./);
  assert.equal(it.refused.focus, "joinCode", "the code is what to type again");
  assert.deepEqual(asked(it), [["join_home", { code: "7KQ4-M2XP" }], ["join_home", { code: "7KQ4-M2XP" }], ["use_home", { id: "studio" }]]);
  assert.doesNotMatch(it.there.text, /Connect to your bots/);
});

test("a server takes one line to paste, and then its code", { skip }, async () => {
  const it = await visit(["On a server", { read: "line" }, "Copy", { type: ["joinCode", "guccibot://join/r8tw3hnc"] }, { read: "link" }, "Connect", { see: "The soup is on" }], { page: null, homes: "alone", isFirst: true });
  // The line in the docs of the installer, or it would download nothing.
  const [line] = /curl \S+ \S+install-home\.sh \| sh/.exec(readFileSync(new URL("../../../docs/home-server.md", import.meta.url), "utf8"));
  assert.ok(it.line.text.includes(line), line);
  assert.equal(it.link.fields.joinCode, "R8TW-3HNC");
  assert.deepEqual(asked(it), [["copy", { text: line }], ["join_home", { code: "R8TW-3HNC" }], ["use_home", { id: "server" }]]);
});

test("the first device that joins a new server chooses who runs its bots", { skip }, async () => {
  const it = await visit(["On a server", { type: ["joinCode", "R8TW3HNC"] }, "Connect", { see: "The soup is on" }, { view: { phase: { is: "choosing" } } }, { wait: 100 }, { read: "asked" }],
    { page: null, homes: "alone", isFirst: true });
  assert.match(it.asked.text, /Choose a provider Your bots on my-vm think with it/);
  assert.doesNotMatch(it.asked.text, /Set up your server|Where should your bots live/);
});

test("someone who has bots is never asked where they live", { skip }, async () => {
  const { chat } = await visit([{ read: "chat" }], { page: null, homes: "alone" });
  assert.match(chat.text, /The dashboard tests are running/);
  assert.doesNotMatch(chat.text, /Where should your bots live/);
});

test("Devices opens from App settings, renames and shares this computer, and goes back", { skip }, async () => {
  const it = await visit(["Settings", "Open Devices", { read: "here" }, "Other devices can join", "Back to App settings", { read: "back" }], { page: null, homes: "alone", width: 400 });
  assert.match(it.here.text, /Devices Your bots and chats live on one computer.*No other device yet/);
  assert.equal(it.here.focus, "Devices");
  assert.match(it.back.text, /App settings/);
  assert.deepEqual(asked(it), [["share_here", { on: true }]]);
});

test("a device is added with a code that's read out in groups, can be cancelled, and says who came", { skip }, async () => {
  const it = await visit(["Add a device", { see: "Good for" }, { read: "code" }, "Copy link", { read: "copied" }, "Cancel", { read: "cancelled" }, "Add a device", { see: "Good for" }, { arrive: true }, { see: "was added" }, { read: "added" }],
    { page: "devices", homes: "alone", width: 400 });
  assert.equal(it.code.focus, "Code: 7 K Q 4, M 2 X P");
  assert.match(it.code.text, /7KQ4 M2XP Or copy the link and paste it on the other computer\. .*Good for (5:00|4:5\d) Copy link Cancel/);
  assert.match(it.copied.text, /Copied/);
  assert.doesNotMatch(it.cancelled.text, /Good for|ran out|was added/);
  assert.match(it.added.text, /Kitchen laptop Mac · On now.*Kitchen laptop was added\./);
  assert.deepEqual(asked(it), [["share_here", { on: true }], "invite_device", ["copy", { text: "guccibot://join/7KQ4M2XP?at=192.168.1.20%3A4711" }], "cancel_invite", "invite_device"]);
});

test("a code from outside opens the right page and fills in the field, and only the user's own press joins", { skip }, async () => {
  const from = /Something outside GucciBot, such as a website or a message, filled this in\. Only join if it’s the code of your own computer\./;
  const first = await visit([{ see: "Where should your bots live?" }, { offer: "guccibot://join/7KQ4M2XP" }, { see: "Something outside" }, { read: "filled" }, { press: "Enter" }, { wait: 700 }, { read: "later" }, "Connect", { see: "The soup is on" }],
    { page: null, homes: "alone", isFirst: true, width: 400 });
  assert.match(first.filled.text, from);
  assert.deepEqual([first.filled.fields.joinCode, first.filled.focus], ["7KQ4-M2XP", "Connect to your bots"]);
  assert.ok(first.filled.disabled.includes("Connect"), "a click that was meant for something else can't join");
  assert.equal(first.later.calls, 0, "nothing joins by itself");
  assert.deepEqual(asked(first), [["join_home", { code: "7KQ4-M2XP" }], ["use_home", { id: "studio" }]]);

  const link = "guccibot://join/7KQ4M2XP?at=192.168.1.20%3A4711";
  const chat = await visit([{ write: "Half a message" }, { offer: link }, { see: "Something outside" }, { read: "filled" }, { type: ["joinCode", "R8TW3HNC"] }, { read: "own" }, "Close Devices", { read: "closed" }],
    { page: null, homes: "devices", width: 400 });
  assert.match(chat.filled.text, /Devices .*Join another home/);
  assert.match(chat.filled.text, from);
  assert.deepEqual([chat.filled.fields.joinCode, chat.filled.focus], [link, "Devices"]);
  assert.doesNotMatch(chat.own.text, from, "what they type themselves came from nowhere else");
  assert.equal(chat.closed.focus, "Message", "the page doesn't come back");
  assert.deepEqual(asked(chat), []);

  const signedIn = await visit([{ see: "Your computers" }, { offer: link }, { see: "Connect to your bots" }, { read: "filled" }], { page: null, homes: "alone", account: "in", isFirst: true, width: 400 });
  assert.equal(signedIn.filled.fields.joinCode, link);
});

test("removing a device and forgetting a home ask first, and say what it means", { skip }, async () => {
  const it = await visit([{ read: "all" }, "Remove Cameron’s laptop", { read: "remove" }, "Cancel", "Remove Cameron’s laptop", "Remove", { read: "removed" },
    "Forget my-vm", { read: "forget" }, "Forget", { read: "forgotten" }], { page: "devices", homes: "devices" });
  assert.match(it.all.text, /Cameron’s laptop Windows PC · On now.*Old laptop Device · Last seen on/);
  assert.match(it.all.text, /Cameron’s MacBook Connected on your network.*my-vm Connected over the internet/);
  assert.match(it.remove.text, /It can’t see or use the bots on this computer any more\. Your bots and chats stay\./);
  assert.equal(it.remove.focus, "Cancel");
  assert.doesNotMatch(it.removed.text, /Cameron’s laptop/);
  assert.match(it.forget.text, /This device stops showing the bots and chats on my-vm\. They stay there, and keep working\./);
  assert.doesNotMatch(it.forgotten.text, /my-vm/);
  assert.deepEqual(asked(it), [["remove_device", { id: "laptop" }], ["forget_home", { id: "server" }]]);
  assert.notEqual(it.focus, "nowhere");
});

test("a device that uses another home adds and removes the devices of that home, apart from this computer's", { skip }, async () => {
  const it = await visit([{ read: "all" }, "Add a device", { see: "Good for" }, { read: "code" }, { arrive: true }, { see: "was added" }, { read: "added" }, "Remove Kitchen laptop", { read: "remove" }, "Remove", { read: "removed" },
    "Add a device", { see: "Good for" }, "Cancel", { standing: away }, { read: "away" }], { page: "devices", homes: "elsewhere", width: 400 });
  assert.match(it.all.text, /Devices that joined Cameron’s MacBook Cameron’s PC .*Cameron’s laptop .*to use the bots on Cameron’s MacBook.*This computer Name on.*Devices that joined this computer No other device yet/);
  assert.match(it.code.text, /7KQ4 M2XP Or copy the link .*Good for/);
  assert.match(it.added.text, /Kitchen laptop was added\..*Devices that joined this computer No other device yet/);
  assert.match(it.remove.text, /can’t see or use the bots on Cameron’s MacBook any more/);
  assert.doesNotMatch(it.removed.text, /Kitchen laptop Mac/);
  assert.match(it.away.text, /Devices that joined Cameron’s MacBook They show here, and you can add one, once Cameron’s MacBook can be reached\./);
  assert.deepEqual(asked(it), [["invite_device", { home: "studio" }], ["remove_device", { id: "kitchen", home: "studio" }], ["invite_device", { home: "studio" }], ["cancel_invite", { home: "studio" }]]);

  await visit([{ see: "Computer-in" }, "Add a device", { see: "Good for" }], { page: "devices", homes: "elsewhere", longNames: true, width: 400 });
});

test("switching homes shows who it waits for, then that home's bots, and Settings says which computer it means", { skip }, async () => {
  const it = await visit(["Use Cameron’s MacBook", { read: "waiting" }, { see: "The soup is on" }, { read: "there" }, "Settings", { read: "settings" }, { press: "Escape" }, "Bot settings", { type: ["folder", " /srv/site "] }, "Add",
    { read: "profile" }], { page: "devices", homes: "devices" });
  assert.match(it.waiting.text, /Connecting to Cameron’s MacBook… Trying your network and the internet\. Use the bots on this computer/);
  assert.doesNotMatch(it.waiting.text, /dashboard tests/, "the chat of the last home is gone");
  assert.match(it.there.text, /Cameron’s MacBook/);
  assert.match(it.settings.text, /These are for Cameron’s MacBook, the computer your bots live on\..*Your bots live on Cameron’s MacBook/);
  assert.match(it.profile.text, /Attached folders on Cameron’s MacBook/);
  assert.deepEqual(acts(it).filter(([name]) => name === "addBotFolder"), [["addBotFolder", { id: chef, folder: "/srv/site" }]]);
});

/** What Enter does, or "Send now" with a `turn`. */
const sent = (text, turn = null) => ["submit", { bot: potato, text, revision: 0, turn }];

test("a gap under two seconds shows nothing, and what was sent in it goes out after", { skip }, async () => {
  const it = await visit([{ standing: { is: "connecting" } }, { write: "Quick one" }, "Send Message", { wait: 900 }, { read: "gap" }, { standing: { is: "connected", route: "local" } }, { wait: 100 }],
    { page: null, homes: "elsewhere" });
  assert.doesNotMatch(it.gap.text, /Connecting to|Can’t reach|Sends when/);
  assert.deepEqual(acts(it), [sent("Quick one")]);
});

test("while the home can't be reached the chat stays readable, and a message waits for it", { skip }, async () => {
  const it = await visit([{ standing: away }, { wait: 2100 }, { read: "away" }, { write: "Is dinner ready?" }, "Send Message", { read: "held" }, "Don’t send", { read: "kept" }, "Send Message",
    { standing: { is: "connecting" } }, { read: "trying" }, { standing: { is: "connected", route: "relay" } }, { wait: 100 }, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.match(it.away.text, /Can’t reach Cameron’s MacBook since .*Still trying, on your network and over the internet/);
  assert.match(it.away.text, /The dashboard tests are running/);
  assert.ok(it.away.disabled.includes("Chef") || it.away.disabled.some((name) => name.startsWith("Chef")), "another chat can't be opened now");
  assert.match(it.held.text, /Sends when Cameron’s MacBook is back\./);
  assert.equal(it.kept.focus, "Message");
  assert.equal(it.kept.calls, it.away.calls, "nothing goes to a home that isn't there");
  assert.match(it.trying.text, /Can’t reach Cameron’s MacBook/, "another try doesn't change the words");
  assert.doesNotMatch(it.back.text, /Can’t reach|Sends when/);
  assert.deepEqual(acts(it), [sent("Is dinner ready?")]);
});

test("a message that waited goes out once a home that started again can take it", { skip }, async () => {
  const back = { standing: { is: "connected", route: "local" } };
  const it = await visit([{ standing: away }, { write: "Are you back yet?" }, "Send Message", { view: { canSubmit: false } }, back, { wait: 100 }, { read: "starting" }, { view: { canSubmit: true } }, { wait: 100 }, { read: "ready" }],
    { page: null, homes: "elsewhere" });
  assert.match(it.starting.text, /Sends when Potato is ready\./);
  assert.equal(it.starting.fields.Message, "Are you back yet?");
  assert.doesNotMatch(it.ready.text, /Sends when/);
  assert.deepEqual(acts(it), [sent("Are you back yet?")], "nothing goes out before that");
});

/** The draft that the home has. One that just started has none, and its `revision` is 0 again. */
const draft = (more) => ({ view: { isConnected: true, draft: { ...view.draft, ...more } } });
const cat = { id: "cat", name: "cat.png" }, dog = { id: "dog", name: "dog.png" };
const there = { standing: { is: "connected", route: "local" } }, pause = { wait: 100 };
const lost = "Cameron’s MacBook doesn’t have the image for this message any more. Attach it again before you send this.";

test("a message that waited for its home isn't sent without its pictures", { skip }, async () => {
  const send = [{ write: "Which breed is it?" }, "Send Message"];
  const it = await visit([draft({ images: [cat], revision: 2 }), { standing: away }, ...send, draft({}), there, pause, { read: "back" },
    draft({ images: [dog] }), { read: "again" }, "Send Message", pause, { read: "sent" }], { page: null, homes: "elsewhere" });
  assert.ok(it.back.text.includes(lost), it.back.text);
  assert.equal(it.back.fields.Message, "Which breed is it?");
  assert.doesNotMatch(it.again.text + it.sent.text, /any more/);
  assert.deepEqual(acts(it), [["type", { bot: potato, text: "Which breed is it?" }], sent("Which breed is it?")], "once it's there again");

  const only = await visit([draft({ images: [cat, dog] }), { standing: away }, "Send Message", draft({}), there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.match(only.back.text, /doesn’t have the images for this message any more\. Attach them again before you send this\./, "a message of only pictures doesn't vanish without a word");
  assert.deepEqual(acts(only).filter(([name]) => name === "submit"), []);

  // They change their mind while the home starts.
  const kept = await visit([draft({ images: [cat] }), { standing: away }, ...send, { view: { canSubmit: false, draft: view.draft } }, there, pause, "Don’t send", pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.ok(kept.back.text.includes(lost), kept.back.text);
});

test("a message that waited goes out with its pictures when the home still has them", { skip }, async () => {
  const it = await visit([draft({ images: [cat, dog] }), { standing: away }, { write: "Which breed is it?" }, "Send Message", there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.doesNotMatch(it.back.text, /any more/);
  assert.deepEqual(acts(it), [sent("Which breed is it?")]);
});

test("a message that waits never goes out with a picture that the user took out", { skip }, async () => {
  const why = "Can’t reach Cameron’s MacBook now, so nothing was changed. Try again when it’s back.", words = "Which breed is it?";
  const held = [draft({ images: [cat, dog] }), { standing: away }, { write: words }, "Send Message"], submits = (it) => acts(it).filter(([name]) => name === "submit");
  // The picture is still at the home when that fails.
  const fails = await visit([...held, { breaks: why }, "Remove dog.png", pause, { read: "failed" }, { breaks: null }, there, pause, { read: "back" }, "Send Message"], { page: null, homes: "elsewhere" });
  assert.ok(fails.failed.text.includes(why));
  assert.doesNotMatch(fails.failed.text, /Sends when/);
  assert.equal(fails.back.fields.Message, words);
  assert.deepEqual(submits(fails), [sent(words)], "only once they press Send again");
  const works = await visit([...held, "Remove dog.png", draft({ images: [cat] }), there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.doesNotMatch(works.back.text, /any more/);
  assert.deepEqual(submits(works), []);
});

test("a picture that came while an edit had no answer is one of the message's too", { skip }, async () => {
  const it = await visit([{ hangs: "type" }, { write: "Which breed is it?" }, draft({ images: [cat] }), { standing: away }, "Send Message", draft({}), there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.ok(it.back.text.includes(lost), it.back.text);
  assert.deepEqual(acts(it).filter(([name]) => name === "submit"), []);
});

test("a draft keeps its words when its home starts again, and says that the pictures are gone", { skip }, async () => {
  const words = "Which breed is it?", before = draft({ text: words, images: [cat], revision: 2 });
  const it = await visit([before, { standing: away }, pause, draft({}), there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.equal(it.back.fields.Message, words);
  assert.ok(it.back.text.includes(lost), it.back.text);
  assert.deepEqual(acts(it), [["type", { bot: potato, text: words }]], "the home has the words again too");

  const typed = await visit([before, { standing: away }, { write: "And its age?" }, draft({}), there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.equal(typed.back.fields.Message, "And its age?");
  assert.ok(typed.back.text.includes(lost), typed.back.text);

  // It went out, and the page only hears of that now.
  const gone = await visit([before, { standing: away }, pause, draft({ revision: 3 }), there, pause, { read: "back" }], { page: null, homes: "elsewhere" });
  assert.equal(gone.back.fields.Message, "");
  assert.doesNotMatch(gone.back.text, /any more/);
  assert.deepEqual(acts(gone), []);
});

/** From the bots of another computer to those of this one, and back. The first bot has the same id on both. */
const toHere = ["Your bots live on", "Use this computer", "Close Devices", { wait: 100 }];
const backThere = ["Settings", "Open Devices", "Use Cameron’s MacBook", { wait: 500 }];
const twins = { page: null, homes: "elsewhere", isTwin: true };
const isBack = { standing: { is: "connected", route: "local" }, home: "studio" };
/** What the message box had go to each home. */
const written = ({ went }) => went.filter(({ what }) => ["type", "submit"].includes(what)).map(({ to, what }) => [to, what]);

test("a message that waits for its home goes to no other one, and goes out once the user is back there", { skip }, async () => {
  const it = await visit([{ standing: away }, { write: "Is dinner ready?" }, "Send Message", ...toHere, { read: "here" }, isBack, ...backThere, { read: "back" }], twins);
  assert.equal(it.here.fields.Message, "Written here", "this computer keeps its own draft");
  assert.doesNotMatch(it.here.text, /Sends when/);
  assert.deepEqual(written(it), [["studio", "submit"]]);
  assert.deepEqual(acts(it), [sent("Is dinner ready?")]);
  assert.doesNotMatch(it.back.text, /Sends when/);
});

test("what was typed for a home out of reach waits there, and leaves the draft of this computer alone", { skip }, async () => {
  const it = await visit([{ standing: away }, { write: "Half a thought" }, ...toHere, { read: "here" }, { write: "Another one" }, { wait: 100 }, isBack, ...backThere, { read: "back" }], twins);
  assert.equal(it.here.fields.Message, "Written here");
  assert.equal(it.back.fields.Message, "Half a thought");
  assert.deepEqual(written(it), [["this", "type"], ["studio", "type"]]);
  assert.deepEqual(acts(it).filter(([name]) => name === "type").map(([, { text }]) => text), ["Another one", "Half a thought"]);
});

test("a waiting message stays with its bot when the user looks at another one", { skip }, async () => {
  const there = { standing: { is: "connected", route: "local" } }, isReady = (canSubmit, current) => ({ view: { canSubmit, current } });
  const it = await visit([{ standing: away }, { write: "Is dinner ready?" }, "Send Message", isReady(false, potato), there, { wait: 100 }, isReady(true, chef), { wait: 100 }, { read: "other" },
    isReady(false, potato), { wait: 100 }, { read: "waits" }, isReady(true, potato), { wait: 100 }, { read: "sent" }], { page: null, homes: "elsewhere" });
  assert.notEqual(it.other.fields.Message, "Is dinner ready?");
  assert.doesNotMatch(it.other.text, /Sends when/);
  assert.equal(it.waits.fields.Message, "Is dinner ready?");
  assert.match(it.waits.text, /Sends when Potato is ready\./);
  assert.doesNotMatch(it.sent.text, /Sends when/);
  assert.deepEqual(acts(it), [sent("Is dinner ready?")]);
});

test("all that goes to the bots says whose bots the user saw, and what was meant for others isn't done", { skip }, async () => {
  const steps = [{ write: "Hello" }, "Send Message", "Usage", { wait: 100 }, "Done", { behind: "server" }, { write: "And now?" }, "Send Message", { see: "You just went to other bots. Try again." }];
  const { went } = await visit(steps, { page: "vault", homes: "elsewhere", width: 1240 });
  assert.ok(went.length > 6, JSON.stringify(went));
  assert.deepEqual(went.filter(({ at }) => at !== "studio"), []);
  assert.deepEqual([...new Set(went.map(({ to }) => to))], ["studio", "server"]);
  const here = await visit([{ write: "Hello" }, "Send Message"], { page: null });
  assert.deepEqual([...new Set(here.went.map(({ at }) => at))], ["this"]);
});

test("Stop and Send now say which reply they're for", { skip }, async () => {
  const reply = (turn) => ({ view: { phase: { is: "thinking" }, canSteer: true, canSubmit: true, turn } });
  const it = await visit([reply(7), "Stop", reply(8), "Stop", { write: "And this" }, "Send now"], { page: null });
  const said = acts(it).filter(([name]) => name !== "type");
  assert.deepEqual(said, [["stop", { bot: potato, turn: 7 }], ["stop", { bot: potato, turn: 8 }], sent("And this", 8)]);
});

test("what's sent is what the field has, also when the home doesn't have that yet", { skip }, async () => {
  const it = await visit([{ write: "Short" }, { hangs: "type" }, { write: "The whole story" }, "Send Message", { view: { phase: { is: "thinking" }, canSteer: true, turn: 3 } }, { write: "And its end" }, "Send now"], { page: null });
  assert.deepEqual(acts(it).filter(([name]) => name !== "type"), [sent("The whole story"), sent("And its end", 3)]);
});

test("an answer names its card, and a message what the bot asked when it was sent", { skip }, async () => {
  const it = await visit([
    { view: { proposed: { id: "rule", bot: potato, question: "Add the rule?" } } }, { wait: 700 }, "Approve",
    { view: { proposed: null, question: { id: "topping", bot: potato, text: "Which topping?", options: ["Cheese", "Ham"], several: false } } }, { wait: 700 }, "Ham", "Send",
    { view: { question: null, secret: { id: "token", bot: potato, name: "TOKEN", why: "to deploy" } } }, { wait: 700 }, "Cancel",
    { view: { secret: null, asked: "first" } }, { standing: away }, { write: "Yes" }, "Send Message", { view: { asked: "second" } },
    { standing: { is: "connected", route: "local" } }, { wait: 100 }], { page: null, homes: "elsewhere" });
  assert.deepEqual(acts(it), [["answerProposal", { id: "rule", yes: true }], ["submit", { ...sent("Yes")[1], asked: "first" }]]);
  assert.deepEqual(it.calls.filter(({ ask }) => /^answer_/.test(ask)),
    [{ ask: "answer_question", id: "topping", picked: { options: [1], other: null } }, { ask: "answer_secret", id: "token", value: null }]);
});

test("a home that refuses says why and what to do", { skip }, async () => {
  const why = "This device was removed there. Get a new code to join it again.";
  const removed = await visit([{ see: why }, "Join again…", { read: "devices" }], { page: null, homes: "elsewhere", standing: { is: "refused", why, fix: "join" } });
  assert.match(removed.devices.text, /Join another home/);
  const older = "GucciBot there is newer. Update GucciBot on this computer.";
  const update = await visit([{ see: older }, "Check for updates", { read: "line" }], { page: null, homes: "elsewhere", standing: { is: "refused", why: older, fix: "updateHere" }, width: 400 });
  assert.match(update.line.text, /GucciBot needs an update here/);
  assert.deepEqual(asked(update), ["check_update"]);
});

test("what doesn't work says so where the user did it, and what they typed stays", { skip }, async () => {
  const why = "Can’t reach Cameron’s MacBook now, so nothing was changed. Try again when it’s back.", open = { homes: "elsewhere" };
  const works = { breaks: null }, breaks = { breaks: why }, says = { see: why };

  const rules = await visit([{ read: "before" }, breaks, { type: ["New rule", "No spoilers"] }, "Add", says, { read: "failed" }, "Dismiss", { read: "dismissed" }, "Turn off:", says, { read: "switched" }, works, "Add", { wait: 100 }, { read: "worked" }], { ...open, page: "rules", width: 1240 });
  assert.equal(rules.failed.fields["New rule"], "No spoilers");
  assert.match(rules.failed.text, /Add Can’t reach/, "under the field, not in the chat next to it");
  assert.ok(!rules.dismissed.text.includes(why));
  assert.ok(rules.before.on.length > 1);
  assert.deepEqual(rules.switched.on, rules.before.on, "a switch that did nothing goes back");
  assert.ok(!rules.worked.text.includes(why));
  assert.equal(rules.worked.fields["New rule"], "");

  const chat = await visit([breaks, { write: "Is dinner ready?" }, "Send Message", says, { read: "failed" }, works, "Send Message", { wait: 100 }, { read: "worked" }], { ...open, page: null, width: 400 });
  assert.equal(chat.failed.fields.Message, "Is dinner ready?");
  assert.deepEqual(acts(chat).filter(([name]) => name === "submit"), [sent("Is dinner ready?"), sent("Is dinner ready?")], "no older draft is sent in its place");
  assert.ok(!chat.worked.text.includes(why));

  const bot = await visit(["New Bot", "Code Scout", breaks, "Create Bot", says, { read: "failed" }, works, "Create Bot", { wait: 100 }, { read: "worked" }, breaks, "New Group", says, "Usage", { wait: 300 }, { read: "usage" }], { ...open, page: null });
  assert.match(bot.failed.text, /voice Create Bot Can’t reach/);
  assert.doesNotMatch(bot.worked.text, /Create Bot/);
  assert.match(bot.usage.text, /^Usage .*Can’t reach/);

  const mail = await visit([breaks, "Disconnect", "Disconnect", says, { read: "failed" }], { ...open, plugins: "connected", page: "plugins:gmail", width: 400 });
  assert.match(mail.failed.text, /Connected as you@example\.com/);
  const t3 = await visit(["Connect T3 Code", breaks, "Open T3 Code", says, { read: "failed" }], {});
  assert.match(t3.failed.text, /Get a sign-in code .*Can’t reach .*Try again$/);
});

test("what only the home's own computer can connect says so before it's pressed, and the rest works from here", { skip }, async () => {
  const open = { homes: "elsewhere", width: 400 }, there = (what) => `You can only ${what} on Cameron’s MacBook, where your bots live. Open GucciBot there.`;
  const none = await visit([{ read: "list" }, "Manage T3 Code", { read: "t3" }, "All plugins", "Connect Notion", "Next", { read: "notion" }, "Next", { type: ["token", "ntn_right"] }, "Connect", { see: "Notion is connected" }], open);
  for (const name of ["T3 Code", "Gmail", "Outlook"]) {
    assert.ok(none.list.disabled.includes(`Connect ${name}`), name);
    assert.ok(none.list.text.includes(there(`connect ${name}`)), name);
  }
  assert.ok(!none.list.disabled.includes("Connect Notion"));
  assert.ok(none.t3.disabled.includes("Connect…") && none.t3.text.includes(there("connect T3 Code")));
  assert.ok(none.notion.text.includes(`Whole Notion ${there("give a bot this")}`));
  assert.deepEqual(none.calls.filter((call) => call.ask === "notion_connect").map(({ mode }) => mode), ["selected"]);

  const broken = await visit([{ see: "usage limit" }, { read: "list" }, "Manage Gmail", { read: "gmail" }, "All plugins", "Manage Notion", { read: "notion" }], { ...open, plugins: "broken" });
  assert.deepEqual(broken.list.disabled.filter((name) => /^(Connect|Reconnect)/.test(name)), ["Reconnect T3 Code", "Reconnect Notion", "Reconnect Gmail", "Reconnect Outlook"]);
  assert.match(broken.list.text, /Google ended this sign-in/, "what's wrong is still there");
  assert.ok(broken.gmail.disabled.includes("Reconnect") && broken.gmail.text.includes(there("connect Gmail")));
  assert.ok(broken.notion.disabled.includes("Reconnect") && broken.notion.text.includes(there("connect a bot to your whole Notion")));

  const outlook = await visit(["Read mail and calendar", { wait: 100 }, { read: "less" }, "Disconnect", { read: "sure" }], { ...open, plugins: "connected", page: "plugins:outlook" });
  assert.ok(outlook.less.text.includes(there("let bots send or add")));
  assert.match(outlook.sure.text, /You can only connect it again on Cameron’s MacBook\./);
  const here = await visit([{ read: "list" }], { homes: "devices" });
  assert.doesNotMatch(here.list.text, /You can only/);
  await visit([{ see: "Computer-in" }], { ...open, longNames: true });
});

test("a computer without a microphone that uses another home only shows the bots", { skip }, async () => {
  const talks = /Start Hands-free|Dictate|Microphone|Hold to talk|Voice input|Hold Ctrl/, steps = [{ wait: 200 }, { labels: "chat" }, "Settings", { labels: "settings" }];
  for (const [more, only] of [[{ homes: "elsewhere", isDeaf: true }, true], [{ homes: "elsewhere" }, false], [{ homes: "alone", isDeaf: true }, false]]) {
    for (const width of [400, 900]) {
      const it = await visit(steps, { page: null, width, ...more }), name = JSON.stringify([more, width]);
      assert.match(it.settings, /at login.*(system tray|menu bar)/, name);
      if (width === 900) assert.match(it.chat, /Check for updates/, name);
      if (!only) {
        assert.match(it.chat, /Start Hands-free|Microphone Settings/, name);
        assert.match(it.settings, /Voice input/, name);
        continue;
      }
      assert.doesNotMatch(it.chat, talks, name);
      assert.match(it.chat, /Send Message/, name);
      assert.doesNotMatch(it.settings, talks, name);
      assert.match(it.settings, /Speech.*Appearance/, name);
    }
  }
});

// Signing in is optional, and only there with a server that can send mail.

test("signing in at the first start shows the user's computers, and one of them can be asked for a code", { skip }, async () => {
  const it = await visit([{ read: "where" }, "Sign in", { read: "email" }, { type: ["email", "nobody"] }, "Send code", { read: "noAddress" }, { type: ["email", " ada@example.com "] }, "Send code", { read: "sent" },
    { type: ["mailCode", "000 000"] }, "Sign in", { read: "wrong" }, { type: ["mailCode", "123 456"] }, "Sign in", { read: "homes" }, "Ask to join Cameron’s MacBook", { read: "asked" }, { see: "shows a code now" }, { read: "shown" },
    { type: ["joinCode", "7kq4m2xp"] }, "Connect", { see: "The soup is on" }], { page: null, homes: "alone", account: "out", isFirst: true, width: 400 });
  assert.match(it.where.text, /On a server.*Have an account\? Sign in$/);
  assert.equal(it.email.focus, "email");
  assert.match(it.noAddress.text, /not an email address/);
  assert.equal(it.noAddress.focus, "email");
  assert.match(it.sent.text, /We sent a code to ada@example\.com\. It works for 10 minutes\./);
  assert.deepEqual([it.sent.focus, it.sent.fields], ["mailCode", { mailCode: "" }]);
  assert.match(it.wrong.text, /That code is wrong/);
  assert.equal(it.wrong.focus, "mailCode");
  assert.equal(it.homes.focus, "Your computers");
  assert.match(it.homes.text, /Cameron’s MacBook On now Ask to join my-vm Can’t be reached now Ask to join/);
  assert.match(it.asked.text, /Asking Cameron’s MacBook for a code…/);
  assert.match(it.shown.text, /Cameron’s MacBook shows a code now\. So does every device that joined it\. Enter it here\./);
  assert.equal(it.shown.focus, "joinCode");
  assert.deepEqual(asked(it), [["send_code", { email: "nobody" }], ["send_code", { email: "ada@example.com" }], ["enter_code", { code: "000000" }], ["enter_code", { code: "123456" }],
    ["ask_home", { id: "studio" }], ["join_home", { code: "7KQ4-M2XP" }], ["use_home", { id: "studio" }]]);
});

test("a home that turns it down or is off says so", { skip }, async () => {
  const it = await visit([{ ends: "refuse" }, "Ask to join Cameron’s MacBook", { see: "turned this down" }, { read: "declined" }, "Ask again", { see: "shows a code now" }, "Cancel", "Ask to join my-vm", { read: "off" }],
    { page: "devices", homes: "alone", account: "in" });
  assert.deepEqual(it.declined.fields.joinCode, "", "the usual field for a code is still there");
  assert.match(it.off.text, /my-vm can’t be reached now\. Turn it on, and it shows a code\./);
  assert.deepEqual(asked(it), [["ask_home", { id: "studio" }], ["ask_home", { id: "studio" }], "cancel_ask", ["ask_home", { id: "server" }]]);
});

test("without a way to sign in, nothing mentions it", { skip }, async () => {
  const first = await visit([{ read: "where" }], { page: null, homes: "alone", isFirst: true }), page = await visit([{ read: "devices" }], { page: "devices", homes: "devices" });
  for (const text of [first.where.text, page.devices.text]) assert.doesNotMatch(text, /account|sign in/i);
});

test("the account on the Devices page adds this computer, ends sign-ins, and is deleted after asking", { skip }, async () => {
  const it = await visit([{ read: "account" }, "Add this computer to your account", { read: "added" }, "Sign out Cameron’s laptop", { read: "ended" }, "Take my-vm off your account", { read: "takeOff" }, "Take off", { read: "off" },
    "Delete account…", { read: "delete" }, "Delete", { read: "deleted" }, "Sign in", { read: "form" }], { page: "devices", homes: "alone", account: "in" });
  assert.match(it.account.text, /cameron@example\.com A new device finds the computers below.*To join one it still needs a code\./);
  assert.match(it.added.text, /Cameron’s PC This computer/);
  assert.doesNotMatch(it.added.text, /Add this computer/);
  assert.match(it.account.text, /Cameron’s laptop Signed in · Last used/);
  assert.doesNotMatch(it.ended.text, /Cameron’s laptop Signed in/);
  assert.match(it.takeOff.text, /Devices that joined it stay joined\./);
  assert.doesNotMatch(it.off.text, /my-vm/);
  assert.match(it.delete.text, /every device is signed out\. Your bots and chats stay/);
  assert.equal(it.delete.focus, "Cancel");
  assert.match(it.deleted.text, /Find your computers by signing in Optional\. You can always join with a code instead\./);
  assert.equal(it.form.focus, "email");
  assert.deepEqual(asked(it), [["share_here", { on: true }], ["add_home", { id: "pc" }], ["end_sign_in", { id: "a2" }], ["drop_home", { id: "server" }], "delete_account"]);
});

test("who wants to join shows over the chat and in Devices with a code, and can be turned down or blocked", { skip }, async () => {
  const steps = [{ knock: true }, { read: "early" }, { see: "Good for" }, { read: "ask" }, "Turn down", { read: "down" }, { knock: true }, { see: "Good for" }, "Block Cameron’s new laptop", { read: "block" }, "Block", { read: "blocked" }];
  for (const [page, homes, place] of [[null, "devices", "this computer"], [null, "elsewhere", "Cameron’s MacBook"], ["devices", "devices", "this computer"]]) {
    const it = await visit(steps, { page, homes, account: "in", width: 400 });
    assert.ok(it.early.text.includes(`Cameron’s new laptop wants to join ${place}`), it.early.text);
    assert.match(it.early.text, /Getting a code…/);
    assert.match(it.ask.text, /enter this code there\. Don’t give it to anyone else\. R8TW 3HNC Good for (5:00|4:5\d)/);
    assert.doesNotMatch(it.down.text, /wants to join/);
    assert.match(it.block.text, /It can’t ask to join any more\./);
    assert.doesNotMatch(it.blocked.text, /wants to join/);
    assert.deepEqual(asked(it), [["turn_down", { id: "ask" }], ["block_ask", { id: "ask" }]]);
  }
});

test("someone who began to sign in at the first start goes on where they were", { skip }, async () => {
  const it = await visit(["Sign in", { type: ["email", "ada@example.com"] }, "Send code", "start again", { read: "again" }], { page: null, homes: "alone", account: "out", isFirst: true, width: 400 });
  assert.equal(it.again.focus, "email");
  const { start } = await visit([{ see: "Your computers" }, { read: "start" }, "Back", { see: "Where should your bots live?" }, "Show your computers", { see: "Your computers" }], { page: null, homes: "alone", account: "in", isFirst: true, width: 400 });
  assert.match(start.text, /Ask one to join it/);
  const empty = await visit([{ see: "No computers yet" }, { read: "empty" }], { page: null, homes: "alone", account: "empty", isFirst: true, width: 400 });
  assert.match(empty.empty.text, /sign in under Account and add it/);
});

test("long names of computers in the account stay in their place", { skip }, async () => {
  for (const width of [400, 900]) await visit([{ see: "Computer-in" }, "Ask to join Computer-in", { see: "Asking" }, { wait: 300 }], { page: "devices", homes: "alone", account: "in", longNames: true, width });
});
