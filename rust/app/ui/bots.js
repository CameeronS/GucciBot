// The bots: in the sidebar, in the menu under the title, making one and deleting one.
import { html, useEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { Choice, Dialog, Field, onArrows } from "./parts.js";

const least = 140, most = 230;

export function Sidebar({ view, onMake, onDelete, children }) {
  const list = useRef(), [menu, setMenu] = useState(null);
  const [width, setWidth] = useState(Number(localStorage.getItem("botSidebarWidth")) || 156);
  useEffect(() => list.current.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" }), [view.current]);
  useEffect(() => {
    document.documentElement.style.setProperty("--sidebar", `${width}px`);
    localStorage.setItem("botSidebarWidth", width);
  }, [width]);
  const drag = (event) => event.target.hasPointerCapture(event.pointerId) && setWidth(Math.min(most, Math.max(least, Math.round(event.clientX))));

  return html`<nav aria-label="Bots" data-tauri-drag-region>
    <div class="list" ref=${list} onKeyDown=${onArrows}>
      ${view.bots.map((bot) => html`<button key=${bot.id} aria-current=${bot.id === view.current ? "true" : null} disabled=${!view.isUsable}
        title=${bot.job ? `${bot.name} · ${bot.job}` : bot.name} onClick=${() => act("switchTo", { id: bot.id })}
        onContextMenu=${(event) => setMenu({ bot, by: pointer(event) })}>
        <${Face} bot=${bot} size=${34} still /><span>${bot.name}</span>
      </button>`)}
    </div>
    <button class="new" disabled=${!view.isUsable} onClick=${onMake}><${Icon} name="plus" size=${13} />New Bot</button>
    ${children}
    <div class="edge" onPointerDown=${(event) => event.target.setPointerCapture(event.pointerId)} onPointerMove=${drag} />
    ${menu && html`<${DeleteMenu} ...${menu} view=${view} onDelete=${onDelete} onClose=${() => setMenu(null)} />`}
  </nav>`;
}

export function BotMenu({ by, view, onMake, onDelete, onClose }) {
  const [menu, setMenu] = useState(null);
  return html`<${Dialog} by=${by} label="Bots" onClose=${onClose}>
    <div class="bot-menu" onKeyDown=${onArrows}>
      <div class="list">
        ${view.bots.map((bot) => {
          const isCurrent = bot.id === view.current;
          return html`<button key=${bot.id} aria-current=${isCurrent ? "true" : null} autofocus=${isCurrent} disabled=${!view.isUsable}
            onClick=${() => (onClose(), act("switchTo", { id: bot.id }))} onContextMenu=${(event) => setMenu({ bot, by: pointer(event) })}>
            <${Face} bot=${bot} mood=${isCurrent ? view.mood : "awake"} size=${38} />
            <span><strong>${bot.name}</strong>${bot.job && html`<small>${bot.job}</small>`}</span>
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
    <${Face} bot=${{ color: 0 }} size=${64} still />
    <h4>Delete ${bot.name}?</h4>
    <p>This can't be undone. Its conversation stays in T3 Code's archive.</p>
    <button class="push large danger" onClick=${() => (onClose(), act("delete", { id: bot.id }))}>Delete</button>
    <button class="push large" autofocus onClick=${onClose}>Cancel</button>
  </div>
</${Dialog}>`;

/** The same as in Rust: brackets would end an order early, and a very long name wouldn't fit anywhere. */
export const tidy = (name) => [...name.split(/[\s()[\]:"“”]+/).filter(Boolean).join(" ")].slice(0, 30).join("").trim();
const plain = (name) => name.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

export function NewBot({ view, onClose }) {
  const [name, setName] = useState(""), [job, setJob] = useState(""), [voice, setVoice] = useState("");
  const isTaken = view.bots.some((it) => plain(it.name) === plain(tidy(name)));
  const canMake = tidy(name) && !isTaken;
  const make = (event) => {
    event.preventDefault();
    if (!canMake) return;
    onClose();
    act("make", { name, job, voice });
  };
  const press = (event) => event.key === "Enter" && !event.shiftKey && !event.isComposing && event.keyCode !== 229 && event.target.tagName === "TEXTAREA" && make(event);
  return html`<${Dialog} label="New Bot" onClose=${onClose}>
    <form class="form" onSubmit=${make} onKeyDown=${press}>
      <h5>New Bot</h5>
      <section>
        <${Field} label="Name" value=${name} onInput=${setName} autofocus />
        <${Field} label="What it does" value=${job} onInput=${setJob} lines=${5} placeholder="Help me plan dinner" class="roomy" />
        <${Choice} label="Voice" value=${voice} shown=${voice || "Pick one for me"} onChange=${setVoice}>
          <option value="">Pick one for me</option>
          ${view.voices.map((it) => html`<option value=${it}>${it}</option>`)}
        </${Choice}>
        ${isTaken && html`<div class="row problem" role="alert">You already have a bot with that name.</div>`}
      </section>
      <footer><button type="button" class="push" onClick=${onClose}>Cancel</button><button class="push default" disabled=${!canMake}>Create</button></footer>
    </form>
  </${Dialog}>`;
}
