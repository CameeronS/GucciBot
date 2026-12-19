// A bot's rules: the button in the chat's header, the panel it opens, and the card for a change the bot proposed.
// Some rules are what the user always allows a bot to do. The bot never reads those, and they can't be edited.
import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Icon } from "./icons.js";
import { Shown } from "./parts.js";

export const rulesOn = (bot) => bot.rules.filter((rule) => rule.isOn).length;

export function RulesButton({ bot, rounds, compact, isOpen, onClick }) {
  const name = rounds ? "Rounds" : "Rules";
  const count = rounds ? (bot.rounds ?? []).filter((round) => !round.paused).length : rulesOn(bot);
  const label = `${name}, ${count} on`;
  return html`<button class=${`rules-button ${isOpen ? "open" : ""}`} aria-label=${label} title=${label} aria-expanded=${isOpen} aria-controls=${name.toLowerCase()} onClick=${onClick}>
    <${Icon} name=${rounds ? "rounds" : "rules"} size=${12} />${!compact && html`<span class="label">${name}</span>`}${count > 0 && html`<span class="count">${count}</span>`}
  </button>`;
}

/** The change a bot proposed. The buttons stay off for a moment, so a click meant for something else can't answer it. */
export function Proposal({ proposed, bot }) {
  const [isReady, setReady] = useState(!!window.demo);
  useLayoutEffect(() => {
    const wait = setTimeout(() => setReady(true), 600);
    return () => clearTimeout(wait);
  }, [proposed.question]);
  return html`<section class="approval proposal" aria-label=${`${bot.name} wants to change its rules`}>
    <div class="asking" role="alert"><span><strong>${bot.name}</strong> wants to change its rules</span></div>
    <p class="selectable">${proposed.question}</p>
    <div class="answers">
      <button type="button" class="push large" disabled=${!isReady} onClick=${() => act("answerProposal", { yes: false })}>Decline</button>
      <button type="button" class="push large default" disabled=${!isReady} onClick=${() => act("answerProposal", { yes: true })}>Approve</button>
    </div>
  </section>`;
}

/** The rules of the bot whose chat the window shows, over the conversation. */
export function Rules({ view, bot, onClose }) {
  const proposed = view.proposed?.bot === bot.id ? view.proposed : null;
  const field = useRef(), [text, setText] = useState("");
  const rules = bot.rules.filter((rule) => !rule.allows), allowed = bot.rules.filter((rule) => rule.allows);
  useLayoutEffect(() => field.current.focus({ preventScroll: true }), []);
  const add = (event) => {
    event.preventDefault();
    if (!text.trim()) return;
    act("addRule", { id: bot.id, text });
    setText("");
  };
  return html`<section class="rules" id="rules" aria-label=${`${bot.name}’s rules`}>
    <div class="rules-head">
      <div><h2>Rules</h2><p>${bot.name} follows these in every message, over its job. A rule like “Ask before deleting files” makes it ask you first.</p></div>
      <button class="tool" aria-label="Close Rules" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
    </div>
    ${proposed && html`<${Proposal} proposed=${proposed} bot=${bot} />`}
    ${rules.length ? html`<ul>${rules.map((rule) => html`<${Rule} key=${rule.id} rule=${rule} bot=${bot} />`)}</ul>`
      : html`<p class="empty">Rules are things ${bot.name} should always or never do, whatever its job.</p>`}
    <form class="add-rule" onSubmit=${add}>
      <input ref=${field} value=${text} placeholder="Add a rule" aria-label="New rule" maxlength="500" onInput=${(event) => setText(event.target.value)} />
      <button class="push large default" disabled=${!text.trim()}>Add</button>
    </form>
    ${allowed.length > 0 && html`
      <h3>Always allowed</h3>
      <p class="allowed">What you chose Always allow for. ${bot.name} doesn’t ask first, unless a rule says to.</p>
      <ul aria-label="Always allowed">${allowed.map((rule) => html`<${Allowed} key=${rule.id} rule=${rule} bot=${bot} />`)}</ul>`}
  </section>`;
}

/** What the user always allows. It can be switched off or removed, but not edited. */
function Allowed({ rule, bot }) {
  const { id, text, isOn } = rule;
  return html`<li class=${isOn ? "" : "off"}>
    <input type="checkbox" role="switch" checked=${isOn} aria-label=${`${isOn ? "Turn off" : "Turn on"}: ${text}`}
      onChange=${(event) => act("switchRule", { id: bot.id, rule: id, isOn: event.target.checked })} />
    <div>
      <span class="rule-text fixed selectable"><${Shown} text=${text} /></span>
      <small>${byline(rule, bot)}</small>
    </div>
    <button class="tool" aria-label=${`Remove: ${text}`} title="Remove" onClick=${() => act("removeRule", { id: bot.id, rule: id })}><${Icon} name="cross" size=${11} /></button>
  </li>`;
}

function Rule({ rule, bot }) {
  const [editing, setEditing] = useState(false);
  const { id, text, isOn } = rule;
  return html`<li class=${isOn ? "" : "off"}>
    <input type="checkbox" role="switch" checked=${isOn} aria-label=${`${isOn ? "Turn off" : "Turn on"}: ${text}`}
      onChange=${(event) => act("switchRule", { id: bot.id, rule: id, isOn: event.target.checked })} />
    <div>
      ${editing ? html`<${Editing} rule=${rule} bot=${bot} onClose=${() => setEditing(false)} />`
        : html`<button class="rule-text" title="Edit" aria-label=${`Edit rule: ${text}`} onClick=${() => setEditing(true)}>${text}</button>`}
      <small>${byline(rule, bot)}</small>
    </div>
    <button class="tool" aria-label=${`Remove rule: ${text}`} title="Remove" onClick=${() => act("removeRule", { id: bot.id, rule: id })}><${Icon} name="cross" size=${11} /></button>
  </li>`;
}

/** The rule's text while the user changes it. Return or clicking away keeps it, and Escape leaves it as it was. */
function Editing({ rule, bot, onClose }) {
  const field = useRef(), isDone = useRef(false);
  useLayoutEffect(() => {
    field.current.focus();
    field.current.select();
  }, []);
  const finish = (keeps) => {
    if (isDone.current) return;
    isDone.current = true;
    const text = field.current.value.trim();
    if (keeps && text && text !== rule.text) act("editRule", { id: bot.id, rule: rule.id, text });
    onClose();
  };
  const press = (event) => {
    if (event.isComposing) return;
    if (event.key === "Enter") finish(true);
    else if (event.key === "Escape") finish(false);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return html`<input ref=${field} class="rule-text" defaultValue=${rule.text} aria-label="Rule" maxlength="500" onKeyDown=${press} onBlur=${() => finish(true)} />`;
}

/** "You · 19 Dec, 14:02", or "Potato · approved by you · 19 Dec". */
function byline(rule, bot) {
  const at = new Date(rule.addedAt), isThisYear = at.getFullYear() === new Date().getFullYear();
  const day = at.toLocaleDateString([], { day: "numeric", month: "short", year: isThisYear ? undefined : "numeric" });
  if (rule.addedBy.type === "user") return `You · ${day}, ${at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  return `${rule.addedBy.name ?? bot.name} · approved by you · ${day}`;
}
