// A bot's rules: the button in the chat's header, the panel it opens, and the card for a change the bot proposed.
// Each rule is of a kind, which the app works out from its words until the user picks one. Some are what the user
// chose Always allow for. The bot never reads those, and they can't be edited or moved.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { useArrivals } from "./arrivals.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { PromptLabel, ComputerChoice, Dialog, Failed, grow, Shown, useSend } from "./parts.js";

export const rulesOn = (bot) => bot.rules.filter((rule) => rule.isOn).length;

export function RulesButton({ bot, rounds, compact, isOpen, onClick }) {
  const name = rounds ? "Rounds" : "Rules";
  const count = rounds ? (bot.rounds ?? []).filter((round) => !round.paused).length : rulesOn(bot);
  const label = `${name}, ${count} on`;
  return html`<button class=${`rules-button ${isOpen ? "open" : ""}`} aria-label=${label} title=${label} aria-expanded=${isOpen} aria-controls=${name.toLowerCase()} onClick=${onClick}>
    <${Icon} name=${rounds ? "rounds" : "rules"} size=${13} />${!compact && html`<span class="label">${name}</span>`}${count > 0 && html`<span class="count" key=${count}>${count}</span>`}
  </button>`;
}

/** The change a bot proposed. The buttons stay off for a moment, so a click meant for something else can't answer it. */
export function Proposal({ proposed, bot }) {
  const [isReady, setReady] = useState(!!window.demo);
  useLayoutEffect(() => {
    const wait = setTimeout(() => setReady(true), 600);
    return () => clearTimeout(wait);
  }, []);
  const answer = (yes) => act("answerProposal", { id: proposed.id, yes });
  const action = proposed.skill ? "wants to save a skill" : "wants to change its rules";
  return html`<section class="approval proposal" aria-label=${`${bot.name} ${action}`}>
    <${PromptLabel} icon="rules">Review changes<//>
    <div class="asking" role="alert"><span><strong>${bot.name}</strong> ${action}</span></div>
    <p class="selectable">${proposed.question}</p>
    ${proposed.skill && html`<p class="input selectable">${proposed.skill}</p>`}
    <div class="answers">
      <button type="button" class="push large" disabled=${!isReady} onClick=${() => answer(false)}>Decline</button>
      <button type="button" class="push large default" disabled=${!isReady} onClick=${() => answer(true)}>Approve</button>
    </div>
  </section>`;
}

/** Each kind of rule, in the order the panel shows them, with what it does. */
const kinds = [
  { kind: "remember", icon: "brain", title: "Remember", says: (name) => `${name} keeps these in mind and uses them when they matter.` },
  { kind: "askFirst", icon: "shield", title: "Ask first", says: (name) => `${name} asks you before an action that matches, even if something else would allow it.` },
  {
    kind: "allowAutomatically",
    icon: "task",
    title: "Allow automatically",
    says: (name) => `${name} does matching actions without asking, unless an Ask first rule matches. Publishing needs separate approval. A quick model decides what matches, so it’s a judgment, not a guarantee.`,
  },
];

export function Rules({ view, bot, open, suspended, text, setText }) {
  const proposed = view.proposed?.bot === bot.id ? view.proposed : null;
  const field = useRef(), send = useSend();
  useLayoutEffect(() => {
    if (!suspended && !document.activeElement.closest(".settings-tabs")) field.current.focus({ preventScroll: true });
  }, [suspended]);
  // The id of the rule whose copy button was clicked, and where the last copies went.
  const [copying, setCopying] = useState(() => open === "ruleCopy" ? bot.rules[0].id : null), [copied, setCopied] = useState("");
  useEffect(() => {
    if (!copied) return;
    const wait = setTimeout(() => setCopied(""), 6000);
    return () => clearTimeout(wait);
  }, [copied]);
  const copy = view.bots.length > 1 && ((id) => (setCopied(""), setCopying(id)));
  const add = (event) => {
    event.preventDefault();
    if (!text.trim()) return;
    send(() => act("addRule", { id: bot.id, text }), () => setText((now) => now === text ? "" : now));
  };
  // A rule that changes to another kind arrives there as a new one does.
  const keyOf = (rule) => `${rule.kind} ${rule.id}`;
  const { place, isNew } = useArrivals(bot.rules.map(keyOf), bot.id);
  const [remember, ...others] = kinds.map(({ kind, icon, title, says }) => {
    const rules = bot.rules.filter((rule) => rule.kind === kind);
    const list = html`<ul aria-label=${title}>${rules.map((rule) => html`
      <${rule.allows ? Allowed : Rule} key=${rule.id} rule=${rule} bot=${bot} isNew=${isNew(keyOf(rule))} onCopy=${copy} />`)}</ul>`;
    const empty = html`<div class="empty">
      <span class="empty-mark"><${Icon} name="rules" size=${17} /></span>
      <p>Rules are things ${bot.name} should always or never do, whatever its job.</p>
    </div>`;
    return (rules.length > 0 || kind === "remember") && html`<div class="rule-group" key=${kind}>
      <h3><${Icon} name=${icon} size=${12} />${title}</h3>
      <p class="says">${says(bot.name)}</p>
      ${rules.length ? list : empty}
    </div>`;
  });
  return html`<section class="rules" id="rules" ref=${place} aria-label=${`${bot.name}’s rules`}>
    <div class="rules-head">
      <h2>Rules</h2>
      <p>${bot.name} goes by these over its job. They count when it’s about to do something, not with every message.</p>
    </div>
    ${proposed && html`<${Proposal} key=${proposed.id} proposed=${proposed} bot=${bot} />`}
    ${view.agents && html`<div class="bot-access">
      <${ComputerChoice} label="Commands and actions" agents=${view.agents} computer=${bot.computer}
        inherit=${{ from: "default", mode: view.agents.computer }}
        onChange=${(computer) => act("chooseBotComputer", { id: bot.id, computer })} />
    </div>`}
    ${remember}
    <form class="add-rule" onSubmit=${add}>
      <${Icon} name="plus" size=${13} />
      <input ref=${field} value=${text} placeholder="Add a rule" aria-label="New rule" maxlength="500" onInput=${(event) => setText(event.target.value)} />
      <button class="push default" disabled=${!text.trim()}>Add</button>
    </form>
    <${Failed} />
    ${others}
    ${!!view.roundHistory?.length && html`<div class="rule-group" key="history">
      <h3><${Icon} name="history" size=${12} />Round history</h3>
      <ul aria-label="Round history">${view.roundHistory.map(({ when, task, result }) => html`
        <li class="past-round selectable"><time datetime=${when}>${new Date(when).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</time><strong>${task}</strong><span>${result}</span></li>`)}</ul>
    </div>`}
    <p class="copied" role="status">${copied && html`<span><${Icon} name="check" size=${12} />${copied}</span>`}</p>
    ${copying && html`<${CopyRules} suspended=${suspended} view=${view} bot=${bot} first=${copying} onCopied=${setCopied} onClose=${() => setCopying(null)} />`}
  </section>`;
}

/** Whether the bot has this rule already. `rules::copy` goes by the same and leaves those out. */
const has = (bot, rule) => bot.rules.some((it) => it.text.trim() === rule.text.trim() && it.kind === rule.kind
  && JSON.stringify(it.allows) === JSON.stringify(rule.allows));

/** Copies some of the bot's rules to other bots. `first` is the one to start with. */
function CopyRules({ view, bot, first, suspended, onCopied, onClose }) {
  const start = useRef(), [picked, setPicked] = useState([first]), [to, setTo] = useState([]), send = useSend();
  useLayoutEffect(() => start.current?.focus(), []);
  if (suspended) return null;
  const rules = bot.rules.filter((rule) => picked.includes(rule.id));
  const hasAll = (other) => rules.length > 0 && rules.every((rule) => has(other, rule));
  const others = view.bots.filter((it) => it.id !== bot.id);
  const chosen = others.filter((it) => to.includes(it.id) && !hasAll(it));
  const toggle = (set, id) => set((ids) => ids.includes(id) ? ids.filter((it) => it !== id) : [...ids, id]);
  const canCopy = rules.length > 0 && chosen.length > 0;
  const copy = (event) => {
    event.preventDefault();
    if (!canCopy) return;
    send(() => act("copyRules", { id: bot.id, rules: rules.map((rule) => rule.id), to: chosen.map((it) => it.id) }), () => {
      onCopied(`Copied to ${chosen.length > 2 ? `${chosen.length} bots` : chosen.map((it) => it.name).join(" and ")}.`);
      onClose();
    });
  };
  return html`<${Dialog} label="Copy Rules" onClose=${onClose}>
    <form class="copy-rules" onSubmit=${copy}>
      <h3>Copy Rules</h3>
      <ul aria-label="Rules">${kinds.flatMap(({ kind, title }) => bot.rules.filter((rule) => rule.kind === kind).map((rule) => html`<li key=${rule.id}><label>
        <input ref=${rule.id === first ? start : null} type="checkbox" checked=${picked.includes(rule.id)} onChange=${() => toggle(setPicked, rule.id)} />
        <span><span class="rule-text"><${Shown} text=${rule.text} /></span><small>${rule.allows ? "Always allow" : title}${!rule.isOn && " · off"}</small></span>
      </label></li>`))}</ul>
      <h4>To</h4>
      <ul class="to" aria-label="To">${others.map((it) => html`<li key=${it.id}><label>
        <input type="checkbox" checked=${chosen.includes(it)} disabled=${hasAll(it)} onChange=${() => toggle(setTo, it.id)} />
        <${Face} bot=${it} size=${24} still /><span>${it.name}</span>
        ${hasAll(it) && html`<small>${rules.length > 1 ? "Has them already" : "Has it already"}</small>`}
      </label></li>`)}</ul>
      <div class="round-actions">
        <button type="button" class="push" onClick=${onClose}>Cancel</button>
        <button class="push default" disabled=${!canCopy}>Copy</button>
      </div>
    </form>
  </${Dialog}>`;
}

const Switch = ({ rule, bot }) => html`<input type="checkbox" role="switch" checked=${rule.isOn} aria-label=${`${rule.isOn ? "Turn off" : "Turn on"}: ${rule.text}`}
  onChange=${(event) => act("switchRule", { id: bot.id, rule: rule.id, isOn: event.target.checked })} />`;

/** What to do with a rule, at the end of its last line. `onCopy` is false when there's no other bot. The text itself is
 * the button that edits, so the pencil is only for the mouse. */
const Tools = ({ rule, bot, removeLabel, onEdit, onCopy }) => html`<div class="row-tools">
  ${onEdit && html`<button class="tool" tabindex="-1" aria-hidden="true" title="Edit" onClick=${onEdit}><${Icon} name="edit" size=${11} /></button>`}
  ${onCopy && html`<button class="tool" aria-label=${`Copy to other bots: ${rule.text}`} title="Copy to other bots" onClick=${() => onCopy(rule.id)}><${Icon} name="copy" size=${11} /></button>`}
  <button class="tool remove-rule" aria-label=${`${removeLabel}: ${rule.text}`} title="Remove" onClick=${() => act("removeRule", { id: bot.id, rule: rule.id })}><${Icon} name="trash" size=${11} /></button>
</div>`;

const rowClass = (rule, isNew) => `rule ${rule.isOn ? "" : "off"} ${isNew ? "new-row" : ""}`;

/** What the user chose Always allow for. It can be switched off or removed, but not edited or moved. */
function Allowed({ rule, bot, isNew, onCopy }) {
  return html`<li class=${rowClass(rule, isNew)}>
    <${Switch} rule=${rule} bot=${bot} />
    <span class="rule-text fixed selectable"><${Shown} text=${rule.text} /></span>
    <div class="rule-meta"><small>Always allow · ${byline(rule, bot)}</small></div>
    <${Tools} rule=${rule} bot=${bot} removeLabel="Remove" onCopy=${onCopy} />
  </li>`;
}

function Rule({ rule, bot, isNew, onCopy }) {
  const [editing, setEditing] = useState(false);
  const edit = () => setEditing(true);
  return html`<li class=${rowClass(rule, isNew)}>
    <${Switch} rule=${rule} bot=${bot} />
    ${editing ? html`
      <${Editing} rule=${rule} bot=${bot} onClose=${() => setEditing(false)} />
      <div class="rule-meta"><small><kbd>Enter</kbd>Save<kbd>Esc</kbd>Cancel</small></div>`
      : html`
      <button class="rule-text" title="Edit" aria-label=${`Edit rule: ${rule.text}`} onClick=${edit}>${rule.text}</button>
      <div class="rule-meta"><${KindChoice} rule=${rule} bot=${bot} /><small>${byline(rule, bot)}</small></div>
      <${Tools} rule=${rule} bot=${bot} removeLabel="Remove rule" onEdit=${edit} onCopy=${onCopy} />`}
  </li>`;
}

/** Moves a rule to another kind. The system draws the menu. */
function KindChoice({ rule, bot }) {
  const shown = kinds.find(({ kind }) => kind === rule.kind)?.title;
  return html`<span class="choice kind" title="Kind of rule"><span>${shown}</span><i><${Icon} name="down" size=${8.8} /></i>
    <select aria-label=${`Kind of rule: ${rule.text}`} value=${rule.kind} onChange=${(event) => act("setRuleKind", { id: bot.id, rule: rule.id, kind: event.target.value })}>
      ${kinds.map(({ kind, title }) => html`<option value=${kind}>${title}</option>`)}
    </select>
  </span>`;
}

/** The rule's text while the user changes it. Return or clicking away keeps it, and Escape leaves it as it was. */
function Editing({ rule, bot, onClose }) {
  const field = useRef(), isDone = useRef(false);
  const fit = () => grow(field.current, 200);
  useLayoutEffect(() => {
    fit();
    field.current.focus();
    field.current.select();
  }, []);
  const finish = async (keeps) => {
    if (isDone.current) return;
    isDone.current = true;
    const text = field.current.value.trim();
    // A rule is one line, also when it was pasted as more.
    const isChanged = keeps && text && text !== rule.text.trim();
    if (!isChanged || await act("editRule", { id: bot.id, rule: rule.id, text: text.replace(/\s*\n\s*/g, " ") })) onClose();
    else isDone.current = false;
  };
  const press = (event) => {
    if (event.isComposing) return;
    if (event.key === "Enter") finish(true);
    else if (event.key === "Escape") finish(false);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return html`<textarea ref=${field} class="rule-text" rows="1" defaultValue=${rule.text} aria-label="Rule" maxlength="500"
    onInput=${fit} onKeyDown=${press} onBlur=${() => finish(true)} />`;
}

/** "You · 19 Dec, 14:02", or "Potato · approved by you · 19 Dec". */
function byline(rule, bot) {
  const at = new Date(rule.addedAt), isThisYear = at.getFullYear() === new Date().getFullYear();
  const day = at.toLocaleDateString([], { day: "numeric", month: "short", year: isThisYear ? undefined : "numeric" });
  if (rule.addedBy.type === "user") return `You · ${day}, ${at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  return `${rule.addedBy.name ?? bot.name} · approved by you · ${day}`;
}
