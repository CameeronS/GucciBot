// What every plugin is made of: its picture, the steps to connect it and the sections of its own page.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { copy, openLink } from "./app.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { Dialog, Failed, Shown, Spinner } from "./parts.js";

// Gmail, Notion and ElevenLabs from Simple Icons (https://simpleicons.org, CC0). The other two are our own drawings.
const marks = {
  t3code: html`<g fill="none" stroke="currentColor" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round">
    <path d="M2.4 6.2h8.4M6.6 6.2v11.6" /><path d="M14 6.2h7l-3.9 4.5a3.7 3.7 0 1 1-3.5 5.2" /></g>`,
  notion: html`<path fill="currentColor" d="M4.459 4.208c.746.606 1.026.56 2.428.466l13.215-.793c.28 0 .047-.28-.046-.326L17.86 1.968c-.42-.326-.981-.7-2.055-.607L3.01 2.295c-.466.046-.56.28-.374.466zm.793 3.08v13.904c0 .747.373 1.027 1.214.98l14.523-.84c.841-.046.935-.56.935-1.167V6.354c0-.606-.233-.933-.748-.887l-15.177.887c-.56.047-.747.327-.747.933zm14.337.745c.093.42 0 .84-.42.888l-.7.14v10.264c-.608.327-1.168.514-1.635.514-.748 0-.935-.234-1.495-.933l-4.577-7.186v6.952L12.21 19s0 .84-1.168.84l-3.222.186c-.093-.186 0-.653.327-.746l.84-.233V9.854L7.822 9.76c-.094-.42.14-1.026.793-1.073l3.456-.233 4.764 7.279v-6.44l-1.215-.139c-.093-.514.28-.887.747-.933zM1.936 1.035l13.31-.98c1.634-.14 2.055-.047 3.082.7l4.249 2.986c.7.513.934.653.934 1.213v16.378c0 1.026-.373 1.634-1.68 1.726l-15.458.934c-.98.047-1.448-.093-1.962-.747l-3.129-4.06c-.56-.747-.793-1.306-.793-1.96V2.667c0-.839.374-1.54 1.447-1.632z" />`,
  gmail: html`<path fill="#4285f4" d="M0 7.6l5.455 4.13v9.273H1.636A1.636 1.636 0 0 1 0 19.366z" />
    <path fill="#34a853" d="M24 7.6l-5.455 4.13v9.273h3.819c.904 0 1.636-.732 1.636-1.636z" />
    <path fill="#ea4335" d="M5.455 4.64 12 9.548l6.545-4.91v7.092L12 16.64l-6.545-4.91z" />
    <path fill="#c5221f" d="M0 7.6V5.457c0-2.023 2.309-3.178 3.927-1.964L5.455 4.64v7.09z" />
    <path fill="#fbbc04" d="M24 7.6V5.457c0-2.023-2.309-3.178-3.927-1.964l-1.528 1.145v7.092z" />`,
  outlook: html`<rect x="8" y="4.2" width="15.4" height="15.6" rx="1.8" fill="#28a8ea" />
    <path fill="#0f5fb4" d="M8 10.4 15.7 15l7.7-4.6V18a1.8 1.8 0 0 1-1.8 1.8H9.8A1.8 1.8 0 0 1 8 18z" />
    <path fill="#7fd0f7" d="M9.8 4.2h11.8a1.8 1.8 0 0 1 1.8 1.8v3.2L15.7 13.6 8 9.2V6a1.8 1.8 0 0 1 1.8-1.8z" />
    <rect x=".6" y="6.4" width="11.6" height="11.6" rx="1.9" fill="#0a66c2" />
    <ellipse cx="6.4" cy="12.2" rx="2.7" ry="3.05" fill="none" stroke="#fff" stroke-width="1.75" />`,
  elevenlabs: html`<path fill="currentColor" d="M5.9 2.4v19.2h3.95V2.4zm8.25 0v19.2h3.95V2.4z" />`,
};

export const Tile = ({ id, size = 42 }) => html`
  <span class="plugin-tile" style=${{ "--tile": `${size}px` }} aria-hidden="true"><svg viewBox="0 0 24 24">${marks[id]}</svg></span>`;

/** A section of a plugin's page: a title, and a card with a row for each thing. */
export const Part = ({ icon, title, children, ...more }) => html`
  <section aria-label=${title} ...${more}>
    <h3><${Icon} name=${icon} size=${13} />${title}</h3>
    <div class="settings-card">${children}<${Failed} /></div>
  </section>`;

/** Copies `text` and says so for a moment. `label` is what that is, for screen readers. */
export function CopyButton({ text, label, children = "Copy" }) {
  const [copied, setCopied] = useState(false), timer = useRef();
  useEffect(() => () => clearTimeout(timer.current), []);
  const press = () => {
    copy(text);
    setCopied(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), 1600);
  };
  return html`<button type="button" class="push copies" data-copied=${copied ? "" : null} aria-label=${label && !copied ? `Copy ${label}` : null} onClick=${press}>
    <${Icon} key=${copied} name=${copied ? "check" : "copy"} size=${11} /><span aria-live="polite">${copied ? "Copied" : children}</span>
  </button>`;
}

export const Command = ({ text }) => html`<div class="command"><code class="selectable">${text}</code><${CopyButton} text=${text} /></div>`;

/** For what only works on the computer the bots live on, as the page in the browser comes back to that one. `home` is what
 * it's called, for a device that joined it. */
export const onlyThere = (home, what) => `You can only ${what} on ${home}, where your bots live. Open GucciBot there.`;
export const againThere = (home) => `You can only connect it again on ${home}.`;
export const OnlyThere = ({ home, what, ...more }) => html`<p class="only-there" ...${more}><${Icon} name="info" size=${12} /><span><${Shown} text=${onlyThere(home, what)} /></span></p>`;

/** What went wrong, where the user can do something about it. */
export const Trouble = ({ text, children }) => text ? html`
  <div class="trouble-note" role="alert"><span><${Icon} name="warning" size=${12} /><span><${Shown} text=${text} /></span></span>${children}</div>` : null;

/** One of a few, with what each one means. One that `isOff` can't be picked. */
export const Options = ({ label, options, value, disabled, onChange }) => html`
  <div class="options" role="radiogroup" aria-label=${label}>
    ${options.map(({ id, name, about, picture, isOff }) => html`<label key=${id} class="option" data-off=${isOff ? "" : null}>
      ${picture}
      <span><strong>${name}</strong>${about && html`<small>${about}</small>`}</span>
      <input type="radio" name=${label} value=${id} checked=${value === id} disabled=${disabled || isOff} onChange=${() => onChange(id)} />
    </label>`)}
  </div>`;

/** A question before something stops. `stops` and `stays` say what that means. */
export const Confirm = ({ title, stops, stays, label, onYes, onClose }) => html`
  <${Dialog} label=${title} role="alertdialog" onClose=${onClose}>
    <div class="alert">
      <h4>${title}</h4>
      <p>${stops}</p>
      ${stays && html`<p>${stays}</p>`}
      <button class="push large danger" onClick=${() => { onClose(); onYes(); }}>${label}</button>
      <button class="push large" autofocus onClick=${onClose}>Cancel</button>
    </div>
  </${Dialog}>`;

/** What the browser has to finish, on a plugin's own page. */
export const Waits = ({ text, onCancel }) => html`<div class="row plugin-waits" role="status"><span>${text}</span><button class="push" onClick=${onCancel}>Cancel</button></div>`;

/** Which bots may use a plugin. */
export const BotAccess = ({ bots, withheld, onChange }) => html`
  <${Part} icon="robot" title="Bots that can use it">
    ${bots.map((bot) => html`<label key=${bot.id} class="row plugin-bot">
      <${Face} bot=${bot} size=${28} still />
      <span>${bot.name}${bot.job && html`<small>${bot.job}</small>`}</span>
      <input type="checkbox" role="switch" aria-label=${bot.name} checked=${!withheld.includes(bot.id)} onChange=${(event) => onChange(bot.id, event.target.checked)} />
    </label>`)}
  </${Part}>`;

/** The last row of a plugin's page. */
export function Disconnect({ name, label = "Disconnect", ...question }) {
  const [isAsking, setAsking] = useState(false);
  return html`<div class="plugin-leave">
    <button class="push danger" onClick=${() => setAsking(true)}>${label}…</button>
    ${isAsking && html`<${Confirm} title=${`${label} ${name}?`} label=${label} ...${question} onClose=${() => setAsking(false)} />`}
    <${Failed} />
  </div>`;
}

/** Follows a sign-in from the click until the app says what came of it. `account` is how it is now. */
export function useSignIn(account) {
  const [asked, setAsked] = useState(null), [came, setCame] = useState(null), now = JSON.stringify(account);
  const isConnecting = account.is === "connecting";
  useEffect(() => {
    if (isConnecting) {
      if (!asked?.isSeen) setAsked({ isSeen: true });
      return;
    }
    if (!asked) return;
    const settle = () => {
      setAsked(null);
      setCame(account);
    };
    if (asked.isSeen || asked.before !== now) return settle();
    // It can fail so fast that it never says it's connecting, and in the same words as the last time.
    if (asked.isQuiet) return;
    const late = setTimeout(settle, 1500);
    return () => clearTimeout(late);
  }, [asked, now]);
  /** `isQuiet` is for when the user can still change their mind, such as while they choose a file. */
  const start = async (work, isQuiet = false) => {
    setCame(null);
    setAsked({ before: now, isQuiet });
    try {
      await work();
    } catch (reason) {
      setAsked(null);
      setCame({ is: "broken", what: typeof reason === "string" ? reason : "That didn’t work. Try again." });
    }
  };
  return { start, isWaiting: isConnecting || !!asked && !asked.isQuiet, isDone: came?.is === "connected", trouble: came?.is === "broken" ? came.what : "" };
}

/** How far the user got with the steps of each plugin, so closing them loses nothing. */
const halfway = new Map();
export const forgetSteps = (key) => halfway.delete(key);

/** What the user did in the steps so far, and how to change it. It starts as `first`, and is kept until the plugin connects
 * or the app closes. A token, key or secret never goes in here. */
export function useHalfway(key, first, isDone) {
  const [now, setNow] = useState(() => ({ ...first, ...halfway.get(key) }));
  const keep = (changes) => {
    halfway.set(key, { ...halfway.get(key), ...changes });
    setNow((now) => ({ ...now, ...changes }));
  };
  useEffect(() => { if (isDone) forgetSteps(key); }, [isDone]);
  return [now, keep];
}

/** Connects a plugin, one small thing at a time.
 *
 * Each of `steps` has a `heading`, its `body` and what `next` does. One with `open` is about a page elsewhere, which is
 * the first thing to click there, and `then` what to do on it or bring back from it. With `browser` the last step is in
 * the browser, and `waiting` is there meanwhile. `done` is there at the end. */
export function Onboarding({ id, title, steps, at, go, browser, waiting, done, onClose }) {
  const place = useRef(), [opened, setOpened] = useState([]);
  const step = done ? { heading: done.heading } : waiting ? { heading: waiting.heading ?? "Finish in your browser" } : steps[at];
  const key = done ? "done" : waiting ? "waiting" : at, all = useRef();
  // There can be fewer once the service knows the user's app, but not while they go through them.
  if (!all.current || !done && !waiting) all.current = steps.length + (browser ? 1 : 0);
  const count = all.current;
  const { next = "Next", run = () => go(at + 1), isReady = true, isBusy, open, then, trouble, more } = step;
  const number = done ? count : waiting ? count : at + 1, isOpened = opened.includes(at);
  useLayoutEffect(() => {
    if (isBusy) return;
    // After trouble that's what to type again, or else to try again.
    const inOrder = trouble ? [".entry input", "[data-next]"] : ["[data-first]", "input:checked", ".onboard-step input", "[data-next]"];
    inOrder.map((it) => place.current.querySelector(`${it}:not(:disabled)`)).find(Boolean)?.focus({ preventScroll: true });
  }, [key, trouble, isBusy]);
  const submit = (event) => {
    event.preventDefault();
    if (done) onClose();
    else if (!waiting && isReady && !isBusy) run();
  };
  const leave = () => {
    openLink(open.address);
    setOpened([...opened, at]);
    // What's next is on this page once they're back.
    (place.current.querySelector(".entry input") ?? place.current.querySelector("[data-next]")).focus({ preventScroll: true });
  };
  return html`<${Dialog} class="sheet onboarding" label=${title} onClose=${onClose}>
    <form ref=${place} autocomplete="off" onSubmit=${submit}>
      <div class="onboard-head">
        <${Tile} id=${id} size=${40} />
        <div><h2>${title}</h2><small aria-live="polite">${done ? "Done" : count > 1 ? `Step ${number} of ${count}` : "One step"}</small></div>
        <button type="button" class="tool" aria-label="Close" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
      </div>
      <div class="onboard-track" aria-hidden="true" data-done=${done ? "" : null}>${Array.from({ length: count }, (_, i) => html`<i data-past=${i < number ? "" : null} />`)}</div>
      ${done ? html`<div class="onboard-step finish" key="done">
          <span class="onboard-mark"><${Icon} name="check" size=${22} line=${2.4} /></span>
          <h3>${done.heading}</h3>
          <p>${done.about}</p>
          ${done.tries && html`<p class="onboard-try"><${Icon} name="sparkles" size=${12} /><span>Try: “${done.tries}”</span></p>`}
          ${done.body}
        </div>`
      : waiting ? html`<div class="onboard-step wait" key="waiting">
          <span class="onboard-mark"><${Spinner} size=${44} label="Waiting" /></span>
          <h3>${step.heading}</h3>
          <p>${waiting.about}</p>
          ${waiting.body}
          <p class="onboard-hint">You can close this. The sign-in goes on, and Plugins shows how it went.</p>
        </div>`
      : html`<div class="onboard-step" key=${at}>
          <h3>${step.heading}</h3>
          ${step.body}
          ${open && html`<button type="button" class=${isOpened ? "push large onboard-open" : "push large default onboard-open"} data-first=${isOpened ? null : ""} onClick=${leave}>
            ${open.label}<${Icon} name="external" size=${11} /></button>`}
          ${then}
          <${Trouble} text=${trouble} />
        </div>`}
      <div class="onboard-foot">
        ${done ? html`${done.more}<button class="push large default" data-first>Done</button>`
          : waiting ? html`<button type="button" class="push large" data-first onClick=${waiting.onCancel}>Cancel</button>`
          : html`${at > 0 && html`<button type="button" class="push large" disabled=${isBusy} onClick=${() => go(at - 1)}>Back</button>`}
            ${more}
            <button class=${open && !isOpened ? "push large" : "push large default"} data-next disabled=${!isReady || isBusy}>${next}</button>`}
      </div>
    </form>
  </${Dialog}>`;
}

/** What to pick on a page elsewhere, with a button to copy what has to be typed there. */
export const Values = ({ values }) => html`<dl class="onboard-values">
  ${values.map(([name, value, isTyped]) => html`<div key=${name}><dt>${name}</dt><dd class="selectable">${value}</dd>${isTyped && html`<${CopyButton} text=${value} label=${name} />`}</div>`)}
</dl>`;

/** What to do on a page elsewhere, in order. */
export const Todo = ({ items }) => html`<ol class="onboard-todo">${items.map((it, i) => html`<li key=${i}><span>${it}</span></li>`)}</ol>`;
