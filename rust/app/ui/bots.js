// The bots: in the sidebar, in the menu under the title, making one and deleting one.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, openWindow } from "./app.js";
import { Appearance, Face, Portrait } from "./face.js";
import { Icon } from "./icons.js";
import { Choice, Dialog, onArrows } from "./parts.js";

const least = 140, most = 230;

/** What each marker means, from least to most pressing, as Rust orders them. */
const alerts = { message: "new message", finished: "finished", question: "needs your answer" };

/** The most pressing thing another bot has for the user, if any. */
export const othersAlert = (view) => Object.keys(alerts).reverse().find((kind) => view.bots.some((bot) => bot.id !== view.current && bot.attention === kind));

const titled = (bot, text) => bot.attention ? `${text} · ${alerts[bot.attention]}` : text;

/** A dot for what a bot has for the user. `hidden` when the button's own label already says so. */
export const Alert = ({ kind, hidden }) => kind ? html`<span class="unread" data-kind=${kind}
  role=${hidden ? null : "img"} aria-label=${hidden ? null : alerts[kind]} aria-hidden=${hidden ? "true" : null} />` : null;

export function Sidebar({ view, creating, onMake, onCancel, onDelete, children }) {
  const list = useRef(), [menu, setMenu] = useState(null);
  const [width, setWidth] = useState(() => Number(localStorage.getItem("botSidebarWidth")) || 178);
  useEffect(() => list.current.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" }), [view.current, creating]);
  useEffect(() => {
    document.documentElement.style.setProperty("--sidebar", `${width}px`);
    localStorage.setItem("botSidebarWidth", width);
  }, [width]);
  const drag = (event) => event.target.hasPointerCapture(event.pointerId) && setWidth(Math.min(most, Math.max(least, Math.round(event.clientX))));

  return html`<nav aria-label="Bots" data-tauri-drag-region>
    <div class="nav-title" data-tauri-drag-region>Bots</div>
    <button class="new" aria-current=${creating ? "page" : null} disabled=${!view.isUsable}
        onClick=${onMake}><${Icon} name="plus" size=${16} line=${1.8} />New Bot</button>
    <div class="list" ref=${list} onKeyDown=${onArrows}>
      ${view.bots.map((bot) => html`<button key=${bot.id} aria-current=${!creating && bot.id === view.current ? "true" : null} disabled=${!view.isUsable}
        title=${titled(bot, bot.job ? `${bot.name} · ${bot.job}` : bot.name)} onClick=${() => { if (creating) onCancel(); act("switchTo", { id: bot.id }); }}
        onContextMenu=${(event) => setMenu({ bot, by: pointer(event) })}>
        <${Face} bot=${bot} size=${30} still /><span>${bot.name}</span><${Alert} kind=${bot.attention} />
      </button>`)}
    </div>
    ${children}
    <button class="preferences" onClick=${() => openWindow("settings")}><${Icon} name="gear" size=${15} />Settings</button>
    <div class="edge" onPointerDown=${(event) => event.target.setPointerCapture(event.pointerId)} onPointerMove=${drag} />
    ${menu && html`<${DeleteMenu} ...${menu} view=${view} onDelete=${onDelete} onClose=${() => setMenu(null)} />`}
  </nav>`;
}

export function BotMenu({ by, view, onMake, onSwitch, onDelete, onClose }) {
  const [menu, setMenu] = useState(null);
  return html`<${Dialog} by=${by} label="Bots" onClose=${onClose}>
    <div class="bot-menu" onKeyDown=${onArrows}>
      <div class="list">
        ${view.bots.map((bot) => {
          const isCurrent = bot.id === view.current;
          return html`<button key=${bot.id} aria-current=${isCurrent ? "true" : null} autofocus=${isCurrent} disabled=${!view.isUsable}
            title=${bot.attention ? titled(bot, bot.name) : null}
            onClick=${() => (onClose(), onSwitch(), act("switchTo", { id: bot.id }))} onContextMenu=${(event) => setMenu({ bot, by: pointer(event) })}>
            <${Face} bot=${bot} mood=${isCurrent ? view.mood : "awake"} size=${38} />
            <span><strong>${bot.name}</strong>${bot.job && html`<small>${bot.job}</small>`}</span>
            <${Alert} kind=${bot.attention} />
            ${isCurrent && html`<${Icon} name="check" size=${13} line=${2} />`}
          </button>`;
        })}
      </div>
      <hr />
      <button class="new" disabled=${!view.isUsable} onClick=${() => (onClose(), onMake())}><${Icon} name="plus" size=${13} />New Bot</button>
    </div>
    ${menu && html`<${DeleteMenu} ...${menu} view=${view} onDelete=${(bot) => (onClose(), onDelete(bot))} onClose=${() => setMenu(null)} />`}
  </${Dialog}>`;
}

/** Where the mouse is, as a place for a menu to open at. */
const pointer = ({ clientX: x, clientY: y }) => ({ left: x, top: y, bottom: y, width: 0 });

const DeleteMenu = ({ bot, by, view, onDelete, onClose }) => html`<${Dialog} by=${by} label=${bot.name} onClose=${onClose}>
  <div class="menu" role="menu"><button role="menuitem" disabled=${!view.isUsable || view.bots.length < 2} onClick=${() => (onClose(), onDelete(bot))}><span>Delete…</span></button></div>
</${Dialog}>`;

export const DeleteBot = ({ bot, onClose }) => html`<${Dialog} label=${`Delete ${bot.name}?`} role="alertdialog" onClose=${onClose}>
  <div class="alert">
    <${Face} bot=${bot} size=${64} still />
    <h4>Delete ${bot.name}?</h4>
    <p>This can't be undone. Its conversation stays in T3 Code's archive.</p>
    <button class="push large danger" onClick=${() => (onClose(), act("delete", { id: bot.id }))}>Delete</button>
    <button class="push large" autofocus onClick=${onClose}>Cancel</button>
  </div>
</${Dialog}>`;

/** The same as in Rust: brackets would end an order early, and a very long name wouldn't fit anywhere. */
const characters = new Intl.Segmenter();
function tidy(name) {
  const words = name.split(/[\s()[\]:"“”]+/).filter(Boolean).join(" ");
  let result = "", count = 0;
  for (const { segment } of characters.segment(words)) {
    if (++count > 30) break;
    result += segment;
  }
  return result.trim();
}

// Mirror roster::plain, including its treatment of accents and the dotless i.
function plain(name) {
  return [...name.normalize("NFC").replace(/[\p{Mn}\p{Me}]/gu, "")].map((letter) => {
    const base = letter.normalize("NFD")[0];
    const c = base < "\u0510" ? base : letter;
    return c === "ı" ? c : c.toLowerCase().toUpperCase().toLowerCase();
  }).join("");
}

const suggestions = [
  { name: "Code Scout", job: "Review my code for bugs and missing tests.", shape: 5, color: 3 },
  { name: "Daily Brief", job: "Summarize progress across my threads.", shape: 7, color: 1 },
  { name: "Wordsmith", job: "Polish my writing and keep my tone.", shape: 4, color: 4 },
  { name: "Trip Planner", job: "Build itineraries around my budget.", shape: 6, color: 5 },
  { name: "Sous Chef", job: "Plan meals with ingredients I have.", shape: 1, color: 6 },
  { name: "Study Buddy", job: "Explain new topics and quiz me.", shape: 2, color: 2 },
];

function taken(bots, name) {
  const wanted = plain(tidy(name));
  return bots.some((bot) => plain(bot.name) === wanted);
}

export function NewBot({ view, speech, appearance, onChange, onClose }) {
  const nameField = useRef(), [name, setName] = useState(""), [job, setJob] = useState(""), [voice, setVoice] = useState("");
  const [details, setDetails] = useState(false), [page, setPage] = useState(0);
  const isTaken = taken(view.bots, name);
  const canMake = view.isUsable && tidy(name) && !isTaken;
  useLayoutEffect(() => nameField.current.focus({ preventScroll: true }), []);

  const make = (event) => {
    event.preventDefault();
    if (!canMake) return;
    act("make", { name, job, voice, appearance });
    onClose();
  };
  const suggest = (item) => {
    let next = item.name, n = 2;
    while (taken(view.bots, next)) next = `${item.name} ${n++}`;
    setName(next);
    setJob(item.job);
    onChange({ color: item.color, shape: item.shape });
    setDetails(true);
    nameField.current.focus();
  };
  const press = (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing && event.keyCode !== 229 && event.target.tagName === "TEXTAREA") make(event);
  };

  return html`<div class=${details ? "creator expanded" : "creator"}>
    <form class="setup" aria-label="New Bot" onSubmit=${make} onKeyDown=${press}>
      <${Portrait} bot=${appearance} size="var(--preview, 88px)" />
      <${Appearance} bot=${appearance} onChange=${onChange} />
      <label class="entry">Name
        <input ref=${nameField} value=${name} placeholder="Give your bot a name" autocomplete="off"
          aria-invalid=${isTaken} aria-describedby=${isTaken ? "duplicate" : null} onInput=${(event) => setName(event.target.value)} />
      </label>
      ${isTaken && html`<p class="problem" role="alert" id="duplicate">You already have a bot with that name.</p>`}
      ${details && html`<div class="details" id="bot-details">
        <label class="entry">What it does
          <textarea rows="2" placeholder="Help me plan dinner" value=${job} onInput=${(event) => setJob(event.target.value)} />
        </label>
        <${Choice} label=${speech?.enabled ? "Local voice" : "Voice"} value=${voice} shown=${voice || "Pick one for me"} onChange=${setVoice}>
          <option value="">Pick one for me</option>
          ${view.voices.map((it) => html`<option value=${it}>${it}</option>`)}
        </${Choice}>
        ${speech?.enabled && !speech.problem && html`<p class="about">ElevenLabs is on. This voice is the fallback.</p>`}
      </div>`}
      <div class="actions">
        <button type="button" class="disclosure" aria-expanded=${details} aria-controls="bot-details"
          onClick=${() => setDetails(!details)}>Role & voice<${Icon} name="down" size=${10} /></button>
        <button class="primary" disabled=${!canMake}>Create Bot<${Icon} name="next" size=${12} /></button>
      </div>
    </form>
    <section class="suggestions" aria-label="Suggestions">
      <div class="section-heading">
        <h2>Suggestions</h2>
        <button class="tool previous" aria-label="Previous suggestions" onClick=${() => setPage((page + suggestions.length - 2) % suggestions.length)}><${Icon} name="chevron" size=${13} /></button>
        <button class="tool" aria-label="More suggestions" onClick=${() => setPage((page + 2) % suggestions.length)}><${Icon} name="chevron" size=${13} /></button>
      </div>
      <div class="examples" aria-live="polite">
        ${suggestions.slice(page, page + 2).map((item) => html`<button key=${item.name} title=${item.job} onClick=${() => suggest(item)}>
          <${Face} bot=${item} size=${38} still />
          <span><strong>${item.name}</strong><small>${item.job}</small></span>
        </button>`)}
      </div>
    </section>
  </div>`;
}
