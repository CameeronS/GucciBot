// The parts that more than one page or screen uses.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, levels, openMicrophoneSettings, thisWindow } from "./app.js";
import { faceColor } from "./face.js";
import { tellAt } from "./failures.js";
import { Icon } from "./icons.js";

export const isMac = navigator.platform.startsWith("Mac");

/** Whether the bots themselves run outside T3 Code. */
export const isDirect = (view) => (view.agents?.runner ?? "t3Code") !== "t3Code";
/** The runners that can run tasks and skills. */
export const taskRunners = { claude: "Claude Code", codex: "Codex", antigravity: "Antigravity" };
/** Everything that can run the bots. */
export const runners = { t3Code: "T3 Code", ...taskRunners, antigravity: "Gemini (Antigravity)" };
const computers = {
  fullAccess: ["Full access", "Runs commands without asking, including those that use linked secrets. It still asks before it publishes, releases, deploys, merges or force-pushes, and when an Ask first rule matches."],
  workspaceOnly: ["Workspace only", "Runs commands and edits inside this bot’s workspace and its attached folders without asking. Actions outside those folders still ask first."],
  alwaysAllow: ["Auto", "A model lets routine commands through and asks about the rest. It can make mistakes."],
  autoAcceptEdits: ["Auto-accept edits", "Allows recognized file edits automatically. Other commands need approval unless a rule allows them."],
  askEveryTime: ["Supervised", "Shows the command and asks first unless an Always allow or Allow automatically rule applies."],
  neverAllow: ["Read-only", "Blocks managed commands and file changes."],
};

export const computerName = (mode) => computers[mode][0];

export function ComputerChoice({ label, agents, computer, inherit, onChange }) {
  const mode = computer ?? inherit?.mode;
  const fallback = inherit && `Use ${inherit.from} (${computerName(inherit.mode)})`;
  return html`
    <${Choice} label=${label} value=${computer ?? ""} shown=${computer ? computerName(computer) : fallback}
      onChange=${(value) => onChange(value || null)}>
      ${inherit && html`<option value="">${fallback}</option>`}
      ${Object.keys(computers).map((id) => html`<option value=${id}>${computerName(id)}</option>`)}
    </${Choice}>
    <p class="computer-help">${computers[mode][1]}
      ${agents.runner === "antigravity" && " Antigravity controls its own tools. Requests it sends to GucciBot still need approval and Read-only blocks them."}
      ${agents.runner === "t3Code" && !agents.isUndecided && " This applies to local runners. T3 Code handles its own permissions."}
    </p>`;
}

const root = document.documentElement.classList;
/** A phone or tablet, with no hotkeys, tray or window buttons. */
export const isHandheld = /iPhone|iPad|Android/.test(navigator.userAgent);
// No window on a computer gets this narrow.
const narrowest = matchMedia("(max-width: 399.9px)");
const showPhone = () => root.toggle("phone", isHandheld || narrowest.matches);
narrowest.addEventListener("change", showPhone);
showPhone();
root.add(isMac ? "mac" : "windows");
// An iPhone lays its keyboard over the page instead of making it shorter.
visualViewport?.addEventListener("resize", () => visualViewport.scale === 1
  && document.documentElement.style.setProperty("--height", `${visualViewport.height}px`));

// A window the user isn't working in looks calmer.
const showFront = () => root.toggle("front", document.hasFocus());
for (const event of ["focus", "blur"]) addEventListener(event, showFront);
showFront();

let windowHidden = false;
const showVisibility = () => root.toggle("background", windowHidden || document.hidden);
thisWindow?.listen("window-hidden", ({ payload }) => {
  windowHidden = payload;
  showVisibility();
});
document.addEventListener("visibilitychange", showVisibility);
showVisibility();

// The browser's own menu has nothing for an app, except where there's text to copy or paste.
addEventListener("contextmenu", (event) => {
  if (!event.target.closest("input, textarea") && !String(getSelection())) event.preventDefault();
});

/** The round buttons. `label` is for screen readers, `help` is the tooltip when it says something else. */
export const Round = ({ icon, label, help = label, size = 34, kind = "", ...more }) => html`
  <button class=${`round ${kind}`} style=${{ width: size, height: size }} aria-label=${label} title=${help} ...${more}>
    <${Icon} name=${icon} size=${size * 0.44} line=${kind === "prominent" && icon === "up" ? 1.8 : kind === "prominent" && icon === "check" ? 2 : undefined} />
  </button>`;

export const MuteButton = ({ view, size }) => html`
  <${Round} size=${size} icon=${view.isMuted ? "muted" : "micOn"} kind=${view.isMuted ? "prominent" : ""}
    label=${view.isMuted ? "Unmute Microphone" : "Mute Microphone"} onClick=${() => act("toggleMute")} />`;

export const HangUpButton = ({ size }) => html`
  <${Round} size=${size} icon="hangUp" kind="red" label="End Call" onClick=${() => act("hangUp")} />`;

/** In place of the voice buttons where the bots can't be talked to. `why` is for the user. A button that's off may not say
 * it itself, so what's around them does. */
export const CantTalk = ({ why, size = 34, icon = "voice", isBusy }) => html`<span class="pair" data-tooltip=${why}>
  ${!isBusy && html`<${Round} size=${size} icon="mic" label=${`Dictate. ${why}`} help=${why} disabled />`}
  <${Round} size=${size} icon=${icon} label=${`Start Hands-free. ${why}`} help=${why} disabled /></span>`;

export const DictationControls = ({ view, size = 34 }) => html`
  <${Round} size=${size} icon="cross" label="Cancel Dictation" onClick=${() => act("cancelDictation")} />
  ${view.phase.is === "dictating"
    ? html`<${Round} size=${size} icon="check" kind="prominent" label="Finish Dictation" help="Finish dictation and edit the text" onClick=${() => act("finishDictation")} />`
    : html`<${Spinner} size=${size} label="Transcribing" />`}`;

/** Calls back with Escape while dictating or recording, which no button has to be in focus for. */
export function useEscape(isOn, then) {
  useEffect(() => {
    if (!isOn) return;
    const press = (event) => event.key === "Escape" && !event.isComposing && then();
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  }, [isOn]);
}

export const microphoneHelp = `To talk, allow microphone access in ${isMac ? "System " : ""}Settings and reopen GucciBot.`;

export const MicrophoneButton = ({ size }) => html`
  <${Round} size=${size} icon="micOff" label="Microphone Settings…" help=${microphoneHelp} onClick=${openMicrophoneSettings} />`;

export const Spinner = ({ size, label }) => html`
  <span class="spinner" style=${{ width: size, height: size }} role="status" aria-label=${label}>
    <${Turning} />
  </span>`;

export const Notice = ({ text, dismiss, children }) => html`
  <div class="notice" role="alert">
    <${Icon} name="warning" size=${13} />
    <span title=${text}>${text}</span>
    ${children}
    <button class="plain" aria-label="Dismiss" onClick=${dismiss}><${Icon} name="cross" size=${11} /></button>
  </div>`;

/** Tells what the user did in its parent that didn't work, for as long as it's there or until they try something else in
 * it. With `isLast` it's for everything that no other one is for. */
export function Failed({ isLast }) {
  const mark = useRef(), [why, setWhy] = useState("");
  useLayoutEffect(() => tellAt(isLast ? document.body : mark.current.parentElement, setWhy), []);
  useLayoutEffect(() => { if (why) mark.current.nextElementSibling.scrollIntoView({ block: "nearest" }); }, [why]);
  return html`<i hidden ref=${mark} />${why && html`<${Notice} text=${why} dismiss=${() => setWhy("")} />`}`;
}

/** For what the user typed: does `work` only once at a time, and `then` when it worked. Until then it stays there. */
export function useSend() {
  const isBusy = useRef(false);
  return async (work, then) => {
    if (isBusy.current) return;
    isBusy.current = true;
    const worked = await work();
    isBusy.current = false;
    if (worked) then();
  };
}

export const HotkeyLabel = ({ keys }) => html`
  <span class="keys" role="img" aria-label=${keys.join(" ")}>${keys.map((key) => html`<kbd>${key}</kbd>`)}</span>`;

/** The last sounds from the microphone. */
export function SoundLevel({ bot, title }) {
  const [last, setLast] = useState(levels.last);
  useEffect(() => {
    levels.watchers.add(setLast);
    return () => levels.watchers.delete(setLast);
  }, []);
  return html`<span class="level" style=${{ "--color": faceColor(bot) }} title=${title} aria-hidden="true">
    ${last.map((level) => html`<i><b class=${level > 0.05 ? "loud" : ""} style=${level > 0.05 ? { height: `${level * 100}%`, opacity: 0.55 + level * 0.45 } : null} /></i>`)}
  </span>`;
}

/** Calls back when `element` changes size and when our font arrives, which can be after the first draw. */
function onResize(element, then) {
  const watcher = new ResizeObserver(then);
  watcher.observe(element);
  document.fonts.addEventListener("loadingdone", then);
  return () => {
    watcher.disconnect();
    document.fonts.removeEventListener("loadingdone", then);
  };
}

/** Text that gives up its middle, after shrinking a little when it's allowed to. */
export function Middle({ text, shrinks = false }) {
  const place = useRef();
  useLayoutEffect(() => {
    const [, shown] = place.current.children;
    const fit = () => {
      shorten();
      // What's after it can use this to move up to it.
      place.current.parentElement.style.setProperty("--spare", `${Math.max(0, place.current.clientWidth - shown.offsetWidth)}px`);
    };
    const shorten = () => {
      const room = place.current.clientWidth, fits = () => shown.offsetWidth <= room + 0.5;
      shown.style.fontSize = "";
      shown.textContent = text;
      if (fits() || !room) return;
      if (shrinks) {
        shown.style.fontSize = `${Math.max(0.85, room / shown.offsetWidth - 0.005)}em`;
        if (fits()) return;
      }
      let [most, least] = [text.length - 1, 1];
      while (least < most) {
        const keep = Math.ceil((least + most) / 2);
        shown.textContent = `${text.slice(0, Math.ceil(keep / 2)).trimEnd()}…${text.slice(text.length - Math.floor(keep / 2)).trimStart()}`;
        if (fits()) least = keep;
        else most = keep - 1;
      }
      shown.textContent = `${text.slice(0, Math.ceil(least / 2)).trimEnd()}…${text.slice(text.length - Math.floor(least / 2)).trimStart()}`;
    };
    fit();
    return onResize(place.current, fit);
  }, [text, shrinks]);
  // The hidden one keeps the place as wide as the whole text wants.
  return html`<span class="middle" ref=${place}><span>${text}</span><span /></span>`;
}

/** The highlight behind what's selected in its parent, which `to` finds. It slides there when that changes, but not when
 * it first shows or the parent changes size. */
export function Glide({ to }) {
  const place = useRef();
  const follow = (moves) => {
    const glide = place.current, parent = glide.parentElement, target = parent.querySelector(to);
    if (!target) return glide.removeAttribute("data-at");
    const box = target.getBoundingClientRect(), from = parent.getBoundingClientRect();
    glide.toggleAttribute("data-moves", moves && glide.hasAttribute("data-at"));
    const sizes = { x: box.left - from.left - parent.clientLeft + parent.scrollLeft, y: box.top - from.top - parent.clientTop + parent.scrollTop,
      w: box.width, h: box.height };
    for (const [name, size] of Object.entries(sizes)) glide.style.setProperty(`--${name}`, `${size}px`);
    glide.setAttribute("data-at", "");
  };
  useLayoutEffect(() => follow(true));
  useLayoutEffect(() => onResize(place.current.parentElement, () => follow(false)), []);
  return html`<i class="glide" ref=${place} aria-hidden="true" />`;
}

// What's in focus can go away or turn off, such as a button that did its work. Then the focus goes to what it was a part
// of, or a screen reader and the Tab key would start over from the top of the window.
/** What was in focus last, followed by everything around it. */
let trail = [];
/** What only turned off, and where its focus is until it's on again. */
let lent = null;
const canFocus = (it) => !!it?.isConnected && !it.matches(":disabled") && !it.closest("[inert]");
const isNowhere = () => !document.activeElement || document.activeElement === document.body;

function homeOf(trail) {
  const near = trail.find((it) => it.isConnected), dialog = [...document.querySelectorAll("dialog:modal")].at(-1);
  if (dialog) return dialog.querySelector("h2, h3, h4") ?? dialog;
  const page = ":is(.app-settings, .bot-panel)", find = (what) => document.querySelector(what);
  // What they type into a card that goes away, such as a secret, may not go on in the message.
  const isTyping = trail[0].matches("textarea, input:not([type=radio], [type=checkbox])") && !trail.some((it) => it.localName === "dialog");
  // The next request takes it as a whole, where Enter or Space does nothing.
  return [near.closest(".approval"), near.closest(page)?.querySelector("h2"), find(".conversation .permission"),
    !isTyping && find("main textarea"), find(`main ${page} h2`)].find((it) => it && canFocus(it));
}

function keepFocus() {
  if (lent && document.activeElement === lent.home && canFocus(lent.from)) return lent.from.focus({ preventScroll: true });
  const [from] = trail;
  if (!from || canFocus(from) || !isNowhere() && document.activeElement !== from) return;
  const home = homeOf(trail);
  if (!home) return;
  if (!home.hasAttribute("tabindex") && home.tabIndex < 0) home.tabIndex = -1;
  home.focus({ preventScroll: true });
  lent = from.isConnected ? { from, home } : null;
}

addEventListener("focusin", ({ target }) => {
  if (target !== lent?.home) lent = null;
  trail = [];
  for (let it = target; it; it = it.parentElement) trail.push(it);
});
// The user can also leave it themselves, such as with a click next to it.
addEventListener("focusout", () => queueMicrotask(() => {
  if (isNowhere() && canFocus(trail[0])) trail = [];
}));
new MutationObserver(keepFocus).observe(document, { subtree: true, childList: true, attributeFilter: ["disabled", "inert"] });

/** Something over the page that Escape or a click outside closes. `by` is what it opens next to. */
export function Dialog({ by, label, onClose, children, ...more }) {
  const place = useRef();
  useLayoutEffect(() => {
    const dialog = place.current;
    dialog.showModal();
    if (by) {
      const from = by.getBoundingClientRect?.() ?? by, { offsetWidth: width, offsetHeight: height } = dialog, gap = 8;
      const below = from.bottom + 6, fitsBelow = below + height <= innerHeight - gap;
      dialog.style.left = `${Math.max(gap, Math.min(innerWidth - width - gap, from.left + (from.width - width) / 2))}px`;
      dialog.toggleAttribute("data-above", !fitsBelow);
      dialog.style.top = `${Math.max(gap, fitsBelow ? below : from.top - 6 - height)}px`;
      addEventListener("blur", onClose);
    }
    return () => {
      removeEventListener("blur", onClose);
      dialog.close();
    };
  }, []);
  // Anything on the dialog itself and not on what's in it is a click outside.
  return html`<dialog ref=${place} class=${by ? "popover" : "sheet"} aria-label=${label} onCancel=${(event) => (event.preventDefault(), onClose())}
    onPointerDown=${(event) => by && event.target === place.current && onClose()} ...${more}>${children}<${Failed} /></dialog>`;
}

/** Moves between the rows of a menu with the arrow keys. */
export const onArrows = (event) => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (!step) return;
  const rows = [...event.currentTarget.querySelectorAll("button:not(:disabled)")], at = rows.indexOf(document.activeElement);
  rows[(at + step + rows.length) % rows.length]?.focus();
  event.preventDefault();
};

export const Row = ({ label, title, help, children }) => html`
  <div class="row" title=${title}><span>${label}${help && html`<small>${help}</small>`}</span>${children}</div>`;
export const Switch = ({ label, help, isOn, onChange }) => html`
  <label class="row">
    <span>${label}${help && html`<small>${help}</small>`}</span>
    <input type="checkbox" role="switch" checked=${isOn} onChange=${(event) => onChange(event.target.checked)} />
  </label>`;

/** A choice in a form. The system draws the menu. */
export const Choice = ({ label, value, shown, onChange, children, disabled }) => html`
  <label class="row">
    <span>${label}</span>
    <span class="choice"><span>${shown}</span><i><${Icon} name="updown" size=${9.5} /></i>
      <select aria-label=${label} value=${value} disabled=${disabled} onChange=${(event) => onChange(event.target.value)}>${children}</select>
    </span>
  </label>`;

/** A text field in a form. With `lines` it grows along with the text, up to as many. */
export function Field({ label, value, onInput, lines, ...more }) {
  const place = useRef();
  useLayoutEffect(() => lines && grow(place.current, 16 * lines), [value]);
  const change = (event) => onInput(event.target.value);
  return html`<label class=${lines ? "row tall" : "row"}><span>${label}</span>
    ${lines ? html`<textarea ref=${place} rows="1" value=${value} onInput=${change} ...${more} />` : html`<input value=${value} onInput=${change} ...${more} />`}
  </label>`;
}

export function grow(text, most) {
  text.style.height = 0;
  text.style.height = `${Math.min(most, text.scrollHeight)}px`;
}

function SizeButtons() {
  const [isMaximized, setMaximized] = useState(false), name = isMaximized ? "Restore" : "Maximize";
  useEffect(() => {
    const look = () => thisWindow?.isMaximized().then(setMaximized);
    look();
    addEventListener("resize", look);
    return () => removeEventListener("resize", look);
  }, []);
  return html`
    <button aria-label="Minimize" onClick=${() => thisWindow?.minimize()}><${Icon} name="minimize" size=${15} /></button>
    <button aria-label=${name} onClick=${() => thisWindow?.toggleMaximize()}><${Icon} name=${name.toLowerCase()} size=${15} /></button>`;
}

/** The window's own buttons, where the system doesn't draw them. */
export const WindowButtons = () => isMac || isHandheld ? null : html`
  <div class="window-buttons">
    <${SizeButtons} />
    <button class="close" aria-label="Close" onClick=${() => thisWindow?.close()}><${Icon} name="close" size=${15} /></button>
  </div>`;

/** Characters that change how text looks or reads without showing themselves: controls, the ones that turn text
 * around, those with no width, and spaces that aren't plain ones. Line breaks and tabs show as they are. */
const hidden = /\r(?!\n)|(?![\n\t\r ])[\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Z}\u034f\u115f\u1160\u3164\uffa0]/gu;

/** Agent's text as text, with every hidden character written out as its code, such as U+202E. */
export function Shown({ text }) {
  const parts = [];
  let from = 0;
  for (const found of text.matchAll(hidden)) {
    parts.push(text.slice(from, found.index));
    const code = `U+${found[0].codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`;
    parts.push(html`<span class="hidden" title="Hidden character">${code}</span>`);
    from = found.index + found[0].length;
  }
  parts.push(text.slice(from));
  return parts;
}

export const tools = { command: "Command", read: "Read file", edit: "Edit file", search: "Search", web: "Web", tool: "Tool" };
export const toolIcons = { command: "command", read: "file", edit: "edit", search: "search", web: "web", tool: "wrench" };
const states = { running: "Running", succeeded: "Succeeded", failed: "Failed", stopped: "Stopped", unknown: "Unknown" };
const marks = { succeeded: "check", failed: "cross", stopped: "stop" };

/** A small ring that turns, for something in a line of text that isn't done yet. */
export const Turning = () => html`
  <svg class="icon turning" width="13" height="13" viewBox="0 0 24 24" stroke-width="3" aria-hidden="true"><circle cx="12" cy="12" r="9" opacity=".22" /><path d="M12 3a9 9 0 0 1 9 9" /></svg>`;

export function Activity({ steps, pause, arrives }) {
  const [open, setOpen] = useState(false);
  const failed = steps.filter((step) => step.status === "failed").length;
  return html`<div class=${arrives ? "tool-activity arrives" : "tool-activity"}>
    <button aria-expanded=${open} onClick=${() => { pause?.(); setOpen(!open); }}>
      ${steps.some((step) => step.status === "running") ? html`<${Turning} />` : html`<${Icon} name="activity" size=${11} />`}
      Activity · ${steps.length} ${steps.length === 1 ? "step" : "steps"}
      ${failed > 0 && html`<span class="failed">· ${failed} failed</span>`}
      <${Icon} name="chevron" size=${10} />
    </button>
    ${open && html`<ol>${steps.map(({ run, id, tool, status }) => html`
      <li key=${JSON.stringify([run, id])} class=${status}>
        <i><${Icon} name=${toolIcons[tool] ?? toolIcons.tool} size=${10.5} /></i>${tools[tool] ?? tools.tool}
        <span>${status === "running" ? html`<${Turning} />` : marks[status] && html`<${Icon} key=${status} name=${marks[status]} size=${9} line=${2.75} />`}${states[status] ?? states.unknown}</span>
      </li>`)}
    </ol>`}
  </div>`;
}
export const PromptLabel = ({ icon, children }) => html`
  <div class="prompt-label"><${Icon} name=${icon} size=${14} />${children}</div>`;
