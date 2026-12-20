// The bots: in the sidebar, in the menu under the title, in groups and teams, making one and deleting one.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Dragged, holdFor, homesOf, takeOut, useDrag } from "./drag.js";
import { Appearance, Face, Portrait } from "./face.js";
import { Icon } from "./icons.js";
import { Choice, Dialog, isDirect, isMac, onArrows } from "./parts.js";
import { Usage } from "./usage.js";

const least = 140, most = 230;

/** What each marker means, from least to most pressing, as Rust orders them. */
const alerts = { message: "new message", finished: "finished", question: "needs your answer" };

/** The most pressing thing these bots have for the user, if any. */
const pressing = (bots) => Object.keys(alerts).reverse().find((kind) => bots.some((bot) => bot.attention === kind));
export const othersAlert = (view) => pressing(view.bots.filter((bot) => bot.id !== view.current));

const titled = (bot, text) => bot.attention ? `${text} · ${alerts[bot.attention]}` : text;

const activities = {
  working: ["Working", html`<circle cx="7" cy="7" r="5" opacity=".22" /><path d="M7 2a5 5 0 0 1 4.7 6.7" />`],
  typing: ["Typing", html`<g stroke="none" fill="currentColor"><circle cx="2" cy="7" r="1.7" /><circle cx="7" cy="7" r="1.7" /><circle cx="12" cy="7" r="1.7" /></g>`],
  round: ["Running Round", html`<path d="M2 6a5.1 5.1 0 0 1 9.5-1.6M12 1.8v3H9M12 8a5.1 5.1 0 0 1-9.5 1.6M2 12.2v-3h3" />`],
  waiting: ["Needs you", html`<path d="M4 10.5H3a1.5 1.5 0 0 1-1.5-1.5V3.5A1.5 1.5 0 0 1 3 2h8a1.5 1.5 0 0 1 1.5 1.5V9a1.5 1.5 0 0 1-1.5 1.5H7l-3 2zM7 4.5V6M7 8v.1" />`],
  speaking: ["Speaking", html`<path d="M1 6v2" /><path d="M5 2v10" /><path d="M9 4v6" /><path d="M13 6v2" />`],
};

/** A dot for what a bot has for the user. `hidden` when the button's own label already says so. */
export const Alert = ({ kind, hidden }) => kind ? html`<span class="unread" data-kind=${kind}
  role=${hidden ? null : "img"} aria-label=${hidden ? null : alerts[kind]} aria-hidden=${hidden ? "true" : null} />` : null;

/** The list as both places show it: the bots on their own, then each group with its bots. */
const arranged = ({ bots, groups }) => [
  { bots: bots.filter((bot) => !groups.some((group) => group.id === bot.group)) },
  ...groups.map((group) => ({ group, bots: bots.filter((bot) => bot.group === group.id) })),
];

/** What both lists do with groups. `make` makes one, whose name the user then gets to change, `menu` opens the menu of a
 * bot or a group, and `title` is a group's name. */
function useGroups(view, onDelete, onTag) {
  const [menu, setMenu] = useState(null), [editing, setEditing] = useState(null), known = useRef(null);
  const expect = () => (known.current = view.groups.map((group) => group.id));
  useLayoutEffect(() => {
    const made = known.current && view.groups.find((group) => !known.current.includes(group.id));
    if (!made) return;
    known.current = null;
    setEditing(made.id);
  }, [view.groups]);
  const make = (bot = null) => (expect(), act("makeGroup", { bot }));
  const close = () => setMenu(null);
  return {
    expect, make,
    menu: (what) => (event) => setMenu({ ...what, by: pointer(event) }),
    title: (group) => editing === group.id ? html`<${InlineEdit} label="Group name" initial=${group.name}
      onSave=${(name) => tidy(name) && act("renameGroup", { id: group.id, name })} onClose=${() => setEditing(null)} />`
      : html`<strong title=${group.name} onDblClick=${() => setEditing(group.id)}>${group.name}</strong>`,
    open: menu && (menu.group
      ? html`<${GroupMenu} ...${menu} view=${view} onRename=${setEditing} onClose=${close} />`
      : html`<${RowMenu} ...${menu} view=${view} onMake=${make} onTag=${onTag} onDelete=${onDelete} onClose=${close} />`),
  };
}

/** Return or clicking away keeps the change, and Escape leaves it as it was. */
function InlineEdit({ label, initial: value, onSave, onClose, ...more }) {
  const field = useRef(), initial = useRef(value).current;
  useLayoutEffect(() => {
    field.current.focus();
    field.current.select();
    // Clicking a button leaves the cursor where it is, so on its own that wouldn't end this.
    const leave = (event) => event.target !== field.current && field.current.blur();
    addEventListener("pointerdown", leave, true);
    return () => removeEventListener("pointerdown", leave, true);
  }, []);
  const keep = ({ target: { value } }) => {
    if (value !== initial) onSave(value);
    onClose();
    document.querySelector("main textarea")?.focus({ preventScroll: true });
  };
  const press = (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    // The list takes the arrows for moving between its rows.
    if (event.key.startsWith("Arrow")) return event.stopPropagation();
    if (event.key !== "Enter" && event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") field.current.value = initial;
    field.current.blur();
  };
  return html`<input ref=${field} aria-label=${label} defaultValue=${initial} autocomplete="off" spellcheck="false" ...${more}
    onKeyDown=${press} onBlur=${keep} onContextMenu=${(event) => event.stopPropagation()} />`;
}

export function Sidebar({ view, creating, settings, onSettings, onMake, onSwitch, onDelete, children }) {
  const [tagging, setTagging] = useState(null);
  const list = useRef(), strip = useRef(), groups = useGroups(view, onDelete, setTagging);
  const { drag, pick } = useDrag(view, list, strip, (drop) => drop.kind === "team" && groups.expect());
  const [width, setWidth] = useState(() => Number(localStorage.getItem("botSidebarWidth")) || 178);
  const [usageOpen, setUsageOpen] = useState(false);
  const [folded, setFolded] = useState(() => JSON.parse(localStorage.getItem("foldedGroups")) ?? []);
  const { chosen, choose, clear, moving } = useSelection(view, creating, folded);
  useEffect(() => list.current.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" }), [view.current, creating]);
  useLayoutEffect(() => {
    document.documentElement.style.setProperty("--sidebar", `${width}px`);
    localStorage.setItem("botSidebarWidth", width);
  }, [width]);
  const resize = (event) => event.target.hasPointerCapture(event.pointerId) && setWidth(Math.min(most, Math.max(least, Math.round(event.clientX))));
  const fold = (id) => {
    const next = folded.includes(id) ? folded.filter((it) => it !== id) : [...folded, id];
    setFolded(next);
    localStorage.setItem("foldedGroups", JSON.stringify(next));
  };
  const drop = drag?.drop, homes = drag ? homesOf(view, drag.bots) : [];
  const click = (event, bot) => {
    if (choose(event, bot.id)) return;
    clear();
    onSwitch();
    act("switchTo", { id: bot.id });
  };

  const row = (bot) => {
    const isChosen = chosen.includes(bot.id), isArmed = drop?.kind === "team" && drop.with === bot.id;
    const [label, glyph] = activities[bot.activity] ?? [];
    const activity = bot.activity === "working" && bot.id === (view.caller?.id ?? view.current) && view.currentStep || label;
    const asking = bot.activity === "waiting" && bot.attention === "question";
    const classes = ["bot", isChosen && "chosen", drag?.bots.some((it) => it.id === bot.id) && "lifted",
      drop?.mark?.bot === bot.id && `drop-${drop.mark.edge}`, drop?.arming === bot.id && "team-arming", isArmed && "team-armed"];
    const editing = tagging === bot.id;
    const actions = editing ? {} : {
      disabled: !view.isUsable, onPointerDown: (event) => pick(event, moving(bot.id)),
      onClick: (event) => click(event, bot), onContextMenu: groups.menu({ bot }),
    };
    return html`<${editing ? "div" : "button"} key=${bot.id} class=${classes.filter(Boolean).join(" ")} data-bot=${bot.id} data-activity=${bot.activity}
        aria-current=${!creating && bot.id === view.current ? "true" : null} ...${actions}
        title=${titled(bot, activity && !asking ? `${bot.name} · ${activity}` : bot.name)}>
      <${Face} bot=${bot} mood=${bot.activity === "speaking" ? "speaking" : "awake"} size=${30} still lit=${!!activity} />
      ${isChosen && html`<span class="tick" role="img" aria-label="selected"><${Icon} name="check" size=${10} line=${2.4} /></span>`}
      <span class="identity">
        <span class="name">${bot.name}</span>
        ${editing ? html`<${InlineEdit} label="Bot tag" initial=${bot.tag ?? ""} placeholder="Tag"
          title="Up to 32 characters. Leave blank to remove." onInput=${limitTag} onCompositionEnd=${limitTag}
          onSave=${(tag) => act("setTag", { id: bot.id, tag })} onClose=${() => setTagging(null)} />`
          : bot.tag && html`<small class="bot-tag" title=${bot.tag}>${bot.tag}</small>`}
        ${activity && html`<small class="bot-activity" aria-hidden=${asking ? "true" : null}>
          <svg viewBox="0 0 14 14" stroke="currentColor" fill="none" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${glyph}</svg>
          <span>${bot.activity === "round" ? html`<span>Running </span>Round` : activity}</span>
        </small>`}
      </span>
      ${isArmed && html`<${Icon} name="team" size=${14} />`}<${Alert} kind=${bot.attention} />
    </>`;
  };

  const section = ({ group, bots }) => {
    const isOpen = !folded.includes(group.id), hidesCurrent = !isOpen && !creating && bots.some((bot) => bot.id === view.current);
    const classes = [group.isTeam ? "team" : "group", drop?.into === group.id && "drop-into"];
    return html`<${Group} key=${group.id} group=${group} class=${classes.filter(Boolean).join(" ")}>
      <div class=${hidesCurrent ? "heading current" : "heading"} onContextMenu=${groups.menu({ group })}>
        <button aria-expanded=${isOpen} aria-label=${group.name} onClick=${() => fold(group.id)}><${Icon} name="chevron" size=${10} /></button>
        ${groups.title(group)}${group.isTeam && html`<${Icon} name="team" size=${10} />`}
        ${!isOpen && html`<${Alert} kind=${pressing(bots)} />`}
      </div>
      ${isOpen && (bots.length ? bots.map(row) : html`<p class=${drop?.mark?.empty === group.id ? "drop-here" : null}>Drag a bot here</p>`)}
    </${Group}>`;
  };

  return html`<nav aria-label="Bots" data-tauri-drag-region style=${{ "--hold": `${holdFor}ms` }}>
    <div class="nav-title" data-tauri-drag-region>Bots</div>
    <div class="making">
      <button class="new" aria-current=${creating ? "page" : null} disabled=${!view.isUsable}
        onClick=${onMake}><${Icon} name="plus" size=${16} line=${1.8} />New Bot</button>
      <button class="tool" aria-label="New Group" title="New Group" disabled=${!view.isUsable} onClick=${() => groups.make()}><${Icon} name="newGroup" size=${15} /></button>
    </div>
    ${chosen.length > 0 && html`<div class="chosen-bar" role="status">
      <span>${chosen.length === 1 ? "1 bot" : `${chosen.length} bots`} selected</span>
      <button class="tool" aria-label="Clear selection" title="Clear selection" onClick=${clear}><${Icon} name="close" size=${14} line=${1.6} /></button>
    </div>`}
    <div class=${homes.length ? "list leaving" : "list"} ref=${list} onKeyDown=${onArrows}
      onClick=${(event) => event.target === list.current && clear()}>
      ${arranged(view).map((part) => part.group ? section(part) : part.bots.map(row))}
    </div>
    ${homes.length > 0 && html`<div ref=${strip} class=${drop?.mark?.out ? "take-out target" : "take-out"}><span>${takeOut(homes)}</span></div>`}
    ${children}
    <div class="preferences">
      <button class="tool" aria-label="Settings" title="Settings" aria-pressed=${settings} onClick=${onSettings}><${Icon} name="gear" size=${15} /></button>
      <button class="tool" aria-label="Usage" title="Usage" aria-haspopup="dialog" onClick=${() => setUsageOpen(true)}><${Icon} name="usage" size=${15} /></button>
    </div>
    <div class="edge" onPointerDown=${(event) => event.target.setPointerCapture(event.pointerId)} onPointerMove=${resize} />
    ${groups.open}
  </nav>
  ${usageOpen && html`<${Usage} direct=${isDirect(view)} onClose=${() => setUsageOpen(false)} />`}
  ${drag && html`<${Dragged} ...${drag} />`}`;
}

/** The bots the user picked to move together. `choose` says whether a click on a row was for that. */
function useSelection(view, creating, folded) {
  const [picked, setPicked] = useState({ ids: [], anchor: null });
  const chosen = picked.ids.filter((id) => view.bots.some((bot) => bot.id === id));
  const shown = arranged(view).flatMap((part) => part.bots);
  const visible = arranged(view).flatMap((part) => part.group && folded.includes(part.group.id) ? [] : part.bots).map((bot) => bot.id);
  const clear = () => setPicked({ ids: [], anchor: null });
  useEffect(() => {
    if (!chosen.length) return;
    const press = (event) => event.key === "Escape" && !event.defaultPrevented && clear();
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  }, [chosen.length > 0]);
  const choose = (event, id) => {
    if (event.shiftKey) {
      const anchor = picked.anchor ?? view.current, [from, to] = [visible.indexOf(anchor), visible.indexOf(id)];
      setPicked({ ids: from < 0 ? [id] : visible.slice(Math.min(from, to), Math.max(from, to) + 1), anchor });
      return true;
    }
    if (isMac ? event.metaKey : event.ctrlKey) {
      const ids = !chosen.length && !creating && id !== view.current ? [view.current] : chosen;
      setPicked({ ids: ids.includes(id) ? ids.filter((it) => it !== id) : [...ids, id], anchor: id });
      return true;
    }
    return false;
  };
  const moving = (id) => chosen.includes(id) ? shown.filter((bot) => chosen.includes(bot.id)).map((bot) => bot.id) : [id];
  return { chosen, choose, clear, moving };
}

/** Everything in a group, as one thing for screen readers and for what's dragged there. */
const Group = ({ group, children, ...more }) => html`<section role="group" aria-label=${group.isTeam ? `${group.name}, team` : group.name}
  data-group=${group.id} ...${more}>${children}</section>`;

export function BotMenu({ by, view, onMake, onSwitch, onDelete, onClose }) {
  const groups = useGroups(view, (bot) => (onClose(), onDelete(bot)));
  const row = (bot) => {
    const isCurrent = bot.id === view.current;
    return html`<button key=${bot.id} aria-current=${isCurrent ? "true" : null} autofocus=${isCurrent} disabled=${!view.isUsable}
      title=${bot.attention ? titled(bot, bot.name) : null}
      onClick=${() => (onClose(), onSwitch(), act("switchTo", { id: bot.id }))} onContextMenu=${groups.menu({ bot })}>
      <${Face} bot=${bot} mood=${isCurrent ? view.mood : "awake"} size=${38} />
      <span><strong>${bot.name}</strong>${bot.job && html`<small>${bot.job}</small>`}</span>
      <${Alert} kind=${bot.attention} />
      ${isCurrent && html`<${Icon} name="check" size=${13} line=${2} />`}
    </button>`;
  };
  const section = ({ group, bots }) => html`<${Group} key=${group.id} group=${group}>
    <div class="heading" onContextMenu=${groups.menu({ group })}>${groups.title(group)}${group.isTeam && html`<${Icon} name="team" size=${10} />`}</div>
    ${bots.map(row)}
  </${Group}>`;
  return html`<${Dialog} by=${by} label="Bots" onClose=${onClose}>
    <div class="bot-menu" onKeyDown=${onArrows}>
      <div class="list">${arranged(view).map((part) => part.group ? section(part) : part.bots.map(row))}</div>
      <hr />
      <button class="new" disabled=${!view.isUsable} onClick=${() => (onClose(), onMake())}><${Icon} name="plus" size=${13} />New Bot</button>
    </div>
    ${groups.open}
  </${Dialog}>`;
}

/** Where the mouse is, as a place for a menu to open at. */
const pointer = ({ clientX: x, clientY: y }) => ({ left: x, top: y, bottom: y, width: 0 });

/** A menu where the mouse is. Each of `rows` is its text and what it does, or nothing when it isn't there now. */
const Menu = ({ by, label, view, rows, onClose, children }) => html`<${Dialog} by=${by} label=${label} onClose=${onClose}>
  <div class="menu" role="menu" onKeyDown=${onArrows}>
    ${rows.filter(Boolean).map(([text, then]) => html`<button role="menuitem" disabled=${!view.isUsable} onClick=${() => (onClose(), then())}><span>${text}</span></button>`)}
    ${children}
  </div>
</${Dialog}>`;

function RowMenu({ bot, by, view, onMake, onTag, onDelete, onClose }) {
  const home = view.groups.find((group) => group.id === bot.group), move = (group) => act("place", { bots: [bot.id], group, before: null });
  const rows = [
    onTag && [bot.tag ? "Edit tag" : "Add tag", () => onTag(bot.id)],
    ...view.groups.filter((group) => group !== home).map((group) => [`Move to ${group.name}`, () => move(group.id)]),
    [`New Group with ${bot.name}`, () => onMake(bot.id)],
    home && [`Take Out of ${home.name}`, () => move(null)],
  ];
  return html`<${Menu} by=${by} label=${bot.name} view=${view} rows=${rows} onClose=${onClose}>
    <div role="group"><button role="menuitem" disabled=${!view.isUsable || view.bots.length < 2} onClick=${() => (onClose(), onDelete(bot))}><span>Delete…</span></button></div>
  </${Menu}>`;
}

const GroupMenu = ({ group: { id, name, isTeam }, by, view, onRename, onClose }) => html`<${Menu} by=${by} label=${name} view=${view} onClose=${onClose} rows=${[
  ["Rename", () => onRename(id)],
  [isTeam ? "Make This a Group" : "Make This a Team", () => act("setTeam", { id, on: !isTeam })],
  ["Ungroup", () => act("removeGroup", { id })],
]} />`;

export const DeleteBot = ({ bot, onClose }) => html`<${Dialog} label=${`Delete ${bot.name}?`} role="alertdialog" onClose=${onClose}>
  <div class="alert">
    <${Face} bot=${bot} size=${64} still />
    <h4>Delete ${bot.name}?</h4>
    <p>This can't be undone. Its conversation stays in T3 Code's archive.</p>
    <button class="push large danger" onClick=${() => (onClose(), act("delete", { id: bot.id }))}>Delete</button>
    <button class="push large" autofocus onClick=${onClose}>Cancel</button>
  </div>
</${Dialog}>`;

const characters = new Intl.Segmenter();
function firstCharacters(text, limit) {
  let result = "", count = 0;
  for (const { segment } of characters.segment(text)) {
    if (++count > limit) break;
    result += segment;
  }
  return result;
}

function limitTag({ target, isComposing }) {
  if (!isComposing && target.value.length > 32) target.value = firstCharacters(target.value, 32);
}

/** The same as in Rust: brackets would end an order early, and a very long name wouldn't fit anywhere. */
function tidy(name) {
  const words = name.split(/[\s()[\]:"“”]+/).filter(Boolean).join(" ");
  return firstCharacters(words, 30).trim();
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
      <${Portrait} bot=${appearance} size="var(--preview, 88px)" still lit />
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
