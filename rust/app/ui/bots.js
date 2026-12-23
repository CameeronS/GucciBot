// The bots: in the sidebar, in the menu under the title, in groups and teams, making one and deleting one.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, importBundle, onDropped, onDropping, readDropped } from "./app.js";
import { Dragged, holdFor, homesOf, takeOut, useDrag } from "./drag.js";
import { Appearance, Face, faceColor, Portrait } from "./face.js";
import { Icon } from "./icons.js";
import { PaletteButton } from "./palette.js";
import { Dialog, Failed, Glide, isDirect, isMac, onArrows, Shown, useSend } from "./parts.js";
import { SearchChoice } from "./search-choice.js";
import { Usage } from "./usage.js";

const least = 176, most = 320, defaultWidth = 236;
const clampWidth = (width) => Math.min(most, Math.max(least, Math.round(width)));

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

/** What a bot does now, in the same words in the sidebar and in its chat. */
export const doing = (bot, activity) => activity === "working" && bot.step || activities[activity]?.[0];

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
  const make = async (bot = null) => {
    expect();
    if (!await act("makeGroup", { bot })) known.current = null;
  };
  const close = () => setMenu(null);
  return {
    expect, make,
    menu: (what) => {
      const open = (event) => {
        event.preventDefault();
        const { clientX: x, clientY: y } = event;
        const by = x || y ? { left: x, top: y, bottom: y, width: 0 } : event.currentTarget;
        setMenu({ ...what, by });
      };
      return {
        onContextMenu: open,
        onKeyDown: (event) => {
          if (event.target.closest("input")) return;
          if (event.key === "ContextMenu" || event.shiftKey && event.key === "F10") open(event);
        },
      };
    },
    title: (group) => editing === group.id ? html`<${InlineEdit} label="Group name" initial=${group.name}
      onSave=${(name) => tidy(name) && act("renameGroup", { id: group.id, name })} onClose=${() => setEditing(null)} />`
      : html`<strong title=${group.name} onDblClick=${() => setEditing(group.id)}>${group.name}</strong>`,
    open: menu && (menu.group
      ? html`<${GroupMenu} ...${menu} view=${view} onRename=${setEditing} onClose=${close} />`
      : html`<${RowMenu} ...${menu} view=${view} onMake=${make} onTag=${onTag} onDelete=${onDelete} onClose=${close} />`),
  };
}

/** Return or clicking away keeps the change, and Escape leaves it as it was. It stays open when it couldn't be kept. */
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
  const keep = async ({ target: { value } }) => {
    if (value !== initial && await onSave(value) === false) return;
    onClose();
    // They can be somewhere else by now.
    if ([document.body, null].includes(document.activeElement)) document.querySelector("main textarea")?.focus({ preventScroll: true });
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

export function Sidebar({ view, creating, settings, onSettings, plugins, onPlugins, onPalette, onMake, onSwitch, onDelete, children }) {
  const [tagging, setTagging] = useState(null);
  const list = useRef(), strip = useRef(), groups = useGroups(view, onDelete, setTagging);
  const { drag, pick } = useDrag(view, list, strip, (drop) => drop.kind === "team" && groups.expect());
  const [width, setWidth] = useState(() => clampWidth(Number(localStorage.getItem("botSidebarWidth")) || defaultWidth));
  const [viewport, setViewport] = useState(innerWidth);
  useEffect(() => {
    const update = () => setViewport(innerWidth);
    addEventListener("resize", update);
    return () => removeEventListener("resize", update);
  }, []);
  const limit = clampWidth(viewport - 406), actual = Math.min(width, limit);
  const [usageOpen, setUsageOpen] = useState(false);
  const [folded, setFolded] = useState(() => JSON.parse(localStorage.getItem("foldedGroups")) ?? []);
  const { chosen, choose, clear, moving } = useSelection(view, creating, folded);
  useEffect(() => list.current.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" }), [view.current, creating]);
  useLayoutEffect(() => {
    document.documentElement.style.setProperty("--sidebar", `${width}px`);
    localStorage.setItem("botSidebarWidth", width);
  }, [width]);
  const resize = (event) => event.currentTarget.hasPointerCapture(event.pointerId) && setWidth(clampWidth(Math.min(limit, event.clientX)));
  const sizeKey = (event) => {
    const step = event.shiftKey ? 1 : 10;
    const next = { ArrowLeft: actual - step, ArrowRight: actual + step, Home: least, End: limit, Enter: defaultWidth }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    setWidth(event.key === "Enter" ? defaultWidth : clampWidth(Math.min(limit, next)));
  };
  const navigate = (event) => {
    const id = event.target.dataset.bot;
    if (!id || !event.altKey || !["ArrowUp", "ArrowDown"].includes(event.key)) return onArrows(event);
    event.preventDefault();
    const bots = moving(id), down = event.key === "ArrowDown";
    const section = arranged(view).find((part) => part.bots.some((bot) => bot.id === id));
    const ids = section.bots.map((bot) => bot.id);
    if (!bots.every((bot) => ids.includes(bot))) return;
    const neighbor = down ? ids.indexOf(bots.at(-1)) + 1 : ids.indexOf(bots[0]) - 1;
    if (!ids[neighbor]) return;
    const before = ids[down ? neighbor + 1 : neighbor] ?? null;
    act("place", { bots, group: section.group?.id ?? null, before });
  };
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
    const activity = doing(bot, bot.activity), glyph = activities[bot.activity]?.[1];
    const asking = bot.activity === "waiting" && bot.attention === "question";
    const classes = ["bot", isChosen && "chosen", drag?.bots.some((it) => it.id === bot.id) && "lifted",
      drop?.mark?.bot === bot.id && `drop-${drop.mark.edge}`, drop?.arming === bot.id && "team-arming", isArmed && "team-armed"];
    const editing = tagging === bot.id;
    const actions = editing ? {} : {
      disabled: !view.isUsable, onPointerDown: (event) => pick(event, moving(bot.id)),
      onClick: (event) => click(event, bot), ...groups.menu({ bot, ids: view.groups.length ? moving(bot.id) : [bot.id] }),
      "aria-keyshortcuts": "Shift+F10 Alt+ArrowUp Alt+ArrowDown",
    };
    return html`<${editing ? "div" : "button"} key=${bot.id} class=${classes.filter(Boolean).join(" ")} data-bot=${bot.id} data-activity=${bot.activity}
        aria-current=${!creating && bot.id === view.current ? "true" : null} ...${actions}
        title=${titled(bot, activity && !asking ? `${bot.name} · ${activity}` : bot.name)}>
      <${Face} bot=${bot} mood=${bot.activity === "speaking" ? "speaking" : "awake"} size=${32} still lit=${!!activity} />
      ${isChosen && html`<span class="tick" role="img" aria-label="selected"><${Icon} name="check" size=${10} line=${2.4} /></span>`}
      <span class="identity">
        <span class="name">${bot.name}</span>
        ${editing ? html`<${InlineEdit} label="Bot tag" initial=${bot.tag ?? ""} placeholder="Tag"
          title="Up to 32 characters. Leave blank to remove." onInput=${limitTag} onCompositionEnd=${limitTag}
          onSave=${(tag) => act("setTag", { id: bot.id, tag })} onClose=${() => setTagging(null)} />`
          : !activity && bot.attention ? html`<small class="attention-label" data-kind=${bot.attention}>${alerts[bot.attention]}</small>`
          : bot.tag ? html`<small class="bot-tag" title=${bot.tag}>${bot.tag}</small>`
          : !activity && bot.job && html`<small class="bot-job">${bot.job}</small>`}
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
      <div class=${hidesCurrent ? "heading current" : "heading"} ...${groups.menu({ group })}>
        <button aria-expanded=${isOpen} aria-label=${group.name} onClick=${() => fold(group.id)}><${Icon} name="chevron" size=${10} /></button>
        ${groups.title(group)}${group.isTeam && html`<${Icon} name="team" size=${10} />`}
        ${!isOpen && html`<${Alert} kind=${pressing(bots)} />`}
      </div>
      ${isOpen && (bots.length ? bots.map(row) : html`<p class=${drop?.mark?.empty === group.id ? "drop-here" : null}>Drag a bot here</p>`)}
    </${Group}>`;
  };

  return html`<nav aria-label="Bots" data-tauri-drag-region style=${{ "--hold": `${holdFor}ms` }}>
    <div class="nav-title" data-tauri-drag-region>Bots</div>
    <${PaletteButton} wide onClick=${onPalette} />
    <div class="making">
      <h2>Your bots</h2>
      <button class="tool" aria-label="New Group" title="New Group" disabled=${!view.isUsable} onClick=${() => groups.make()}><${Icon} name="newGroup" size=${12.5} /></button>
      <button class="new" aria-label="New Bot" title=${`New Bot (${isMac ? "⇧⌘N" : "Ctrl+Shift+N"})`} aria-current=${creating ? "page" : null}
        disabled=${!view.isUsable} onClick=${onMake}><${Icon} name="plus" size=${14} /></button>
    </div>
    ${chosen.length > 0 && html`<div class="chosen-bar" role="status">
      <span>${chosen.length === 1 ? "1 bot" : `${chosen.length} bots`} selected</span>
      <button class="tool" aria-label="Clear selection" title="Clear selection" onClick=${clear}><${Icon} name="close" size=${14} line=${1.6} /></button>
    </div>`}
    <div class=${homes.length ? "list leaving" : "list"} ref=${list} onKeyDown=${navigate}
      onClick=${(event) => event.target === list.current && clear()}>
      ${arranged(view).map((part) => part.group ? section(part) : part.bots.map(row))}
      <${Glide} to="[aria-current]" />
    </div>
    ${homes.length > 0 && html`<div ref=${strip} class=${drop?.mark?.out ? "take-out target" : "take-out"}><span>${takeOut(homes)}</span></div>`}
    <${Failed} />
    ${children}
    <div class="preferences">
      <button class="tool settings-button plugins-button" aria-label="Plugins" title="Plugins" aria-pressed=${plugins} onClick=${onPlugins}><${Icon} name="plug" size=${13.5} />Plugins</button>
      <button class="tool settings-button" aria-label="Settings" title=${`Settings (${isMac ? "⌘" : "Ctrl+"},)`} aria-pressed=${settings}
        onClick=${onSettings}><${Icon} name="gear" size=${13.5} />Settings</button>
      <button class="tool" aria-label="Usage" title="Usage" aria-haspopup="dialog" onClick=${() => setUsageOpen(true)}><${Icon} name="usage" size=${13.5} /></button>
    </div>
    <div class="edge" role="separator" tabindex="0" aria-orientation="vertical" aria-label="Sidebar width"
      aria-valuemin=${least} aria-valuemax=${limit} aria-valuenow=${actual} aria-valuetext=${`${actual} pixels`}
      title="Drag or use arrow keys to resize. Double-click or press Enter to reset."
      onPointerDown=${(event) => !event.button && event.currentTarget.setPointerCapture(event.pointerId)}
      onPointerMove=${resize} onKeyDown=${sizeKey} onDblClick=${() => setWidth(defaultWidth)} />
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
    const press = (event) => event.key === "Escape" && !event.defaultPrevented && !document.querySelector("dialog[open]") && clear();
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
    const isCurrent = bot.id === view.current, [activity] = activities[bot.activity] ?? [];
    return html`<button key=${bot.id} aria-current=${isCurrent ? "true" : null} autofocus=${isCurrent} disabled=${!view.isUsable}
      title=${bot.attention ? titled(bot, bot.name) : null}
      onClick=${() => (onClose(), onSwitch(), act("switchTo", { id: bot.id }))} ...${groups.menu({ bot })}>
      <${Face} bot=${bot} mood=${isCurrent ? view.mood : "awake"} size=${34} />
      <span>
        <strong>${bot.name}</strong>
        ${bot.attention ? html`<small class="attention-label" data-kind=${bot.attention}>${alerts[bot.attention]}</small>`
          : activity ? html`<small class="at-work">${activity}</small>`
          : (bot.tag || bot.job) && html`<small>${bot.tag || bot.job}</small>`}
      </span>
      <${Alert} kind=${bot.attention} />
      ${isCurrent && html`<${Icon} name="check" size=${13} />`}
    </button>`;
  };
  const section = ({ group, bots }) => html`<${Group} key=${group.id} group=${group}>
    <div class="heading" tabindex="0" ...${groups.menu({ group })}>${groups.title(group)}${group.isTeam && html`<${Icon} name="team" size=${10} />`}</div>
    ${bots.map(row)}
  </${Group}>`;
  return html`<${Dialog} by=${by} label="Bots" onClose=${onClose}>
    <div class="bot-menu" onKeyDown=${onArrows}>
      <div class="list">${arranged(view).map((part) => part.group ? section(part) : part.bots.map(row))}</div>
      <div class="make">
        <button class="new" disabled=${!view.isUsable} onClick=${() => (onClose(), onMake())}><i><${Icon} name="plus" size=${13} /></i>New Bot</button>
      </div>
    </div>
    ${groups.open}
  </${Dialog}>`;
}

/** Keep the group picker in the same footprint on narrow windows. */
function Menu({ by, label, view, items, destinations = [], onClose }) {
  const [choosing, setChoosing] = useState(false), returning = useRef(false);
  const showDestinations = () => {
    returning.current = true;
    setChoosing(true);
  };
  const close = () => choosing ? setChoosing(false) : onClose();
  const press = (event) => {
    const { key, target } = event;
    if (choosing && (key === "ArrowLeft" || key === "Escape")) close();
    else if (key === "ArrowRight" && target.hasAttribute("aria-haspopup")) showDestinations();
    else if (key === "Home" || key === "End") {
      const buttons = event.currentTarget.querySelectorAll("button:enabled");
      buttons[key === "Home" ? 0 : buttons.length - 1]?.focus();
    } else return onArrows(event);
    event.preventDefault();
    event.stopPropagation();
  };
  const rows = choosing ? [{ icon: "chevron", text: "Move to", back: true }, ...destinations] : items.filter(Boolean);
  return html`<${Dialog} key=${String(choosing)} by=${by} label=${label} onClose=${onClose}>
    <div class="menu" role="menu" aria-label=${choosing ? "Move to" : label} onKeyDown=${press}>
      ${!choosing && html`<h6 title=${label}>${label}</h6>`}
      ${rows.map(({ icon, text, run, disabled, submenu, danger, back }, index) => html`
        <button role="menuitem" class=${danger ? "danger" : back ? "back" : ""} title=${text}
          autofocus=${choosing ? index === 1 : returning.current && submenu} aria-haspopup=${submenu ? "menu" : null}
          disabled=${!view.isUsable || disabled} onClick=${() => submenu ? showDestinations() : back ? close() : (onClose(), run())}>
          <${Icon} name=${icon} size=${12.5} /><span>${text}</span>
          ${submenu && html`<${Icon} name="chevron" size=${11} />`}
        </button>`)}
    </div>
  </${Dialog}>`;
}

function RowMenu({ bot, ids = [bot.id], by, view, onMake, onTag, onDelete, onClose }) {
  const single = ids.length === 1, bots = view.bots.filter((it) => ids.includes(it.id));
  const homes = homesOf(view, bots);
  const move = (group) => act("place", { bots: ids, group, before: null });
  const destinations = view.groups.filter((group) => bots.some((it) => it.group !== group.id)).map((group) => ({
    icon: group.isTeam ? "team" : "folder", text: group.name, run: () => move(group.id),
  }));
  const items = [
    single && onTag && { icon: "tag", text: bot.tag ? "Edit tag" : "Add tag", run: () => onTag(bot.id) },
    destinations.length && { icon: "folder", text: "Move to", submenu: true },
    single && { icon: "newGroup", text: "New Group with " + bot.name, run: () => onMake(bot.id) },
    homes.length && { icon: "next", text: takeOut(homes), run: () => move(null) },
    single && { icon: "trash", text: "Delete…", danger: true, disabled: view.bots.length < 2, run: () => onDelete(bot) },
  ];
  return html`<${Menu} by=${by} label=${single ? bot.name : ids.length + " bots selected"} view=${view}
    items=${items} destinations=${destinations} onClose=${onClose} />`;
}

const GroupMenu = ({ group: { id, name, isTeam }, by, view, onRename, onClose }) => html`<${Menu} by=${by} label=${name} view=${view} onClose=${onClose} items=${[
  { icon: "edit", text: "Rename", run: () => onRename(id) },
  { icon: isTeam ? "folder" : "team", text: isTeam ? "Make This a Group" : "Make This a Team", run: () => act("setTeam", { id, on: !isTeam }) },
  { icon: "ungroup", text: "Ungroup", danger: true, run: () => act("removeGroup", { id }) },
]} />`;

export const DeleteBot = ({ bot, onClose }) => html`<${Dialog} label=${`Delete ${bot.name}?`} role="alertdialog" onClose=${onClose}>
  <div class="alert">
    <${Face} bot=${bot} mood="asleep" size=${60} still />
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

/** What fits next to and below the form: `wide` puts it all side by side, `count` is how many suggestions show. */
function useRoom(place) {
  const [room, setRoom] = useState("narrow 2");
  useLayoutEffect(() => {
    const look = () => {
      const { clientWidth: width, clientHeight: height } = place.current;
      // Settings can cover this, which leaves no size to go by.
      if (width) setRoom(width >= 680 ? `wide ${height >= 610 ? 6 : 3}` : `narrow ${height >= 700 ? 6 : 2}`);
    };
    look();
    const watcher = new ResizeObserver(look);
    watcher.observe(place.current);
    return () => watcher.disconnect();
  }, []);
  const [shape, count] = room.split(" ");
  return { wide: shape === "wide", count: Number(count) };
}

export function NewBot({ view, speech, appearance, onChange, onClose }) {
  const place = useRef(), { wide, count } = useRoom(place);
  const nameField = useRef(), send = useSend(), [name, setName] = useState(""), [job, setJob] = useState(""), [voice, setVoice] = useState("");
  const [opened, setDetails] = useState(false), [page, setPage] = useState(0), details = wide || opened;
  const [importing, setImporting] = useState(false), [bundle, setBundle] = useState({ json: "", error: "" });
  const load = (text) => text.then((json) => setBundle({ json, error: "" }),
    (reason) => setBundle(({ json }) => ({ json, error: typeof reason === "string" ? reason : "Couldn’t read that file." })));
  const isTaken = taken(view.bots, name);
  const canMake = view.isUsable && tidy(name) && !isTaken;
  const voiceLabel = speech?.enabled ? "Local voice" : "Voice";
  useLayoutEffect(() => {
    if (!importing) nameField.current?.focus({ preventScroll: true });
  }, [importing]);
  useEffect(() => {
    const stop = onDropped(() => {
      setImporting(true);
      load(readDropped());
    });
    return () => stop?.then((it) => it());
  }, []);

  const make = (event) => {
    event.preventDefault();
    if (!canMake) return;
    send(() => act("make", { name, job, voice, appearance }), onClose);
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
  const turn = (by) => setPage((page + by + suggestions.length) % suggestions.length);
  const shown = Array.from({ length: count }, (_, i) => suggestions[(page + i) % suggestions.length]);

  const classes = ["creator", wide && "wide", details && !wide && "expanded"].filter(Boolean).join(" ");
  if (importing) return html`<div class=${classes} ref=${place}><${ImportBot} view=${view} ...${bundle} setBundle=${setBundle} onFile=${(file) => load(file.text())} onBack=${() => setImporting(false)} onClose=${onClose} /></div>`;

  return html`<div class=${classes} ref=${place}>
    <form class="setup" aria-label="New Bot" onSubmit=${make} onKeyDown=${press}>
      <div class="stage">
        <${Portrait} bot=${appearance} size="var(--preview)" still lit />
        <div class="preview-name" aria-hidden="true">
          <strong>${tidy(name) || "Your new bot"}</strong>
          <span>${job.trim() || "Pick a look, a name and a job"}</span>
        </div>
        <${Appearance} bot=${appearance} size=${wide ? 38 : 30} onChange=${onChange} />
      </div>
      <div class="about-bot">
        <label class="entry">Name
          <input ref=${nameField} value=${name} placeholder="Give your bot a name" autocomplete="off"
            aria-invalid=${isTaken} aria-describedby=${isTaken ? "duplicate" : null} onInput=${(event) => setName(event.target.value)} />
        </label>
        ${isTaken && html`<p class="problem" role="alert" id="duplicate"><${Icon} name="warning" size=${10.5} />You already have a bot with that name.</p>`}
        ${details && html`<div class="details" id="bot-details">
          <label class="entry">What it does
            <textarea rows=${wide ? 4 : 3} placeholder="Help me plan dinner" value=${job} onInput=${(event) => setJob(event.target.value)} />
          </label>
          <div class="voice-choice">
            <span>${voiceLabel}</span>
            <${SearchChoice} label=${voiceLabel} value=${voice} onChange=${setVoice}
              items=${[{ value: "", label: "Pick one for me" }, ...view.voices.map((name) => ({ value: name, label: name }))]} />
          </div>
          ${speech?.enabled && !speech.problem && html`<p class="fallback">ElevenLabs is on. This voice is the fallback.</p>`}
        </div>`}
        <div class="actions">
          ${!wide && html`<button type="button" class="disclosure" aria-expanded=${details} aria-controls="bot-details"
            onClick=${() => setDetails(!details)}>Role & voice<${Icon} name="down" size=${10} /></button>`}
          <button class="primary" disabled=${!canMake}>Create Bot<${Icon} name="next" size=${12} /></button>
        </div>
        <${Failed} />
      </div>
    </form>
    <section class="suggestions" aria-label="Suggestions">
      <div class="section-heading">
        <h2>Start from a template</h2>
        <button type="button" class="bundle-toggle" onClick=${() => setImporting(true)}><${Icon} name="upload" size=${11} />Import bundle…</button>
        ${count < suggestions.length && html`
          <button class="tool previous" aria-label="Previous suggestions" onClick=${() => turn(-count)}><${Icon} name="chevron" size=${12} /></button>
          <button class="tool" aria-label="More suggestions" onClick=${() => turn(count)}><${Icon} name="chevron" size=${12} /></button>`}
      </div>
      <div class="examples" aria-live="polite">
        ${shown.map((item) => html`<button key=${item.name} title=${item.job} style=${{ "--color": faceColor(item) }} onClick=${() => suggest(item)}>
          <i><${Face} bot=${item} size=${34} still lit /></i>
          <span><strong>${item.name}</strong><small>${item.job}</small></span>
        </button>`)}
      </div>
    </section>
  </div>`;
}

const counted = (list, one) => Array.isArray(list) && list.length > 0 && `${list.length} ${one}${list.length === 1 ? "" : "s"}`;

/** What's in a bundle, as far as it can be read already. Rust checks it all when it's imported. */
function readBundle(json) {
  try {
    const { name, job, appearance, rules, skills, rounds } = JSON.parse(json);
    if (typeof name !== "string" || !name.trim()) return null;
    const number = (value) => Number.isInteger(value) && value >= 0 ? value : 0;
    return {
      name, face: { shape: number(appearance?.shape), color: number(appearance?.color) },
      about: [counted(rules, "rule"), counted(skills, "skill"), counted(rounds, "round")].filter(Boolean).join(", ") || typeof job === "string" && job,
    };
  } catch {
    return null;
  }
}

function ImportBot({ view, json, error, setBundle, onFile, onBack, onClose }) {
  const [isDropping, setDropping] = useState(false);
  const canImport = view.isUsable && json.trim(), bundle = readBundle(json);
  useEffect(() => {
    const stop = onDropping(setDropping);
    return () => stop?.then((it) => it());
  }, []);
  const submit = (event) => {
    event.preventDefault();
    if (canImport) importBundle(json).then(onClose, (reason) => setBundle({ json, error: String(reason) }));
  };
  const pickFile = (event) => {
    const file = event.target.files?.[0];
    if (file) onFile(file);
  };
  return html`<form class=${`bundle-import ${isDropping ? "dropping" : ""}`} aria-label="Import bot bundle" onSubmit=${submit}>
    <div class="bundle-title">
      <h2>Import a bot</h2>
      <p>A bundle has a bot’s name, look, rules, skills and rounds. You can export one from any bot’s profile.</p>
    </div>
    <label class="entry">Bot bundle JSON
      <textarea rows="8" placeholder='{"version": 1, "name": "Bot Builder", ...}' value=${json} spellcheck="false"
        onInput=${(event) => setBundle({ json: event.target.value, error: "" })} />
    </label>
    <label class="entry bundle-file">Or choose a .json file, or drop it here
      <input type="file" accept=".json,application/json" onChange=${pickFile} />
    </label>
    ${error && html`<p class="problem" role="alert"><${Icon} name="warning" size=${10.5} />${error}</p>`}
    ${bundle && html`<div class="bundle-found" role="status">
      <${Face} bot=${bundle.face} size=${36} still lit />
      <span><strong><${Shown} text=${bundle.name} /></strong>${bundle.about && html`<small><${Shown} text=${bundle.about} /></small>`}</span>
    </div>`}
    <div class="actions">
      <button type="button" class="disclosure" onClick=${onBack}>Back</button>
      <button class="primary" disabled=${!canImport}>Import bundle<${Icon} name="next" size=${12} /></button>
    </div>
  </form>`;
}
