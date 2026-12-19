import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Choice, Dialog, Field, Notice } from "./parts.js";
import { Icon } from "./icons.js";

const sources = { activity: "Recent activity", watched: "Watched threads", pullRequests: "Pull requests" };
const timestamp = new Intl.DateTimeFormat([], { dateStyle: "medium", timeStyle: "short" });

function cadence(minutes) {
  const [size, unit] = minutes % 1440 === 0 ? [1440, "day"] : minutes % 60 === 0 ? [60, "hour"] : [1, "minute"];
  return minutes === size ? `Every ${unit}` : `Every ${minutes / size} ${unit}s`;
}

export function Rounds({ view, bot, open, onClose }) {
  const { id, rounds = [], away } = bot;
  const close = useRef();
  useLayoutEffect(() => close.current.focus({ preventScroll: true }), []);
  const [dialog, show] = useState(() => open === "roundAdd" ? { add: true }
    : open === "roundEdit" && rounds.length ? { edit: rounds[0].id } : null);
  const dismiss = () => show(null);
  const selected = dialog && rounds.find((round) => round.id === (dialog.edit ?? dialog.remove));
  return html`<section class="rules rounds" id="rounds" aria-label=${`${bot.name}’s rounds`}>
    <div class="rules-head">
      <div><h2>Rounds</h2><p>${bot.name} checks for updates and reports what changed. Rounds never take action and only run while T3Bot is open.</p></div>
      <button ref=${close} class="tool" aria-label="Close Rounds" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
    </div>
    ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
    ${away ? html`<p class="empty">Manage ${bot.name}’s rounds on its home computer.</p>`
      : html`<div><button class="push large default" onClick=${() => show({ add: true })}>Add Round</button></div>`}
    ${!rounds.length ? !away && html`<p class="empty">No rounds yet. Schedule a regular check of recent activity, watched threads or pull requests.</p>`
      : html`<ul>${rounds.map((round) => {
        const target = { id, round: round.id };
        return html`<li key=${round.id} class=${round.paused ? "off" : ""}><div>
          <strong class="rule-text">${round.name}</strong>
          <span>${sources[round.source]} · ${cadence(round.minutes)}</span>
          <small>${round.paused ? "Paused" : `Next · ${timestamp.format(round.next)}`}</small>
          <small>${round.last == null ? "No runs yet" : `Last · ${timestamp.format(round.last)}`}</small>
          ${round.result && html`<p class="selectable">${round.result}</p>`}
          ${round.failures > 0 && html`<span class="failures">Failed checks: ${round.failures}</span>`}
          ${!away && html`<div class="round-actions">
            <button class="push large" onClick=${() => act("runRound", target)}>Run Now</button>
            <button class="push large" onClick=${() => act("switchRound", { ...target, paused: !round.paused })}>${round.paused ? "Resume" : "Pause"}</button>
            <button class="push large" onClick=${() => show({ edit: round.id })}>Edit</button>
            <button class="push large danger" onClick=${() => show({ remove: round.id })}>Delete</button>
          </div>`}
        </div></li>`;
      })}</ul>`}
    ${!away && dialog && (dialog.add || selected) && html`<${RoundDialog} id=${id} round=${selected} removing=${dialog.remove != null} onClose=${dismiss} />`}
  </section>`;
}

function RoundDialog({ id, round, removing, onClose }) {
  const [name, setName] = useState(round?.name ?? "");
  const [source, setSource] = useState(round?.source ?? "activity");
  const [interval, setIntervalText] = useState(String(round?.minutes ?? 60));
  const minutes = Number(interval);
  const length = Array.from(name.trim()).length;
  const valid = length > 0 && length <= 60 && Number.isInteger(minutes) && minutes >= 1 && minutes <= 10080;
  const title = removing ? "Delete Round?" : round ? "Edit Round" : "Add Round";
  const save = (event) => {
    event.preventDefault();
    if (removing || !valid) return;
    act("saveRound", { id, round: round?.id ?? null, name: name.trim(), source, minutes });
    onClose();
  };
  const remove = () => {
    act("removeRound", { id, round: round.id });
    onClose();
  };
  return html`<${Dialog} label=${title} onClose=${onClose}>
    <form class="round-editor form" onSubmit=${save}>
      <h3>${title}</h3>
      ${removing ? html`<p>“${round.name}” will stop running. This can’t be undone.</p>` : html`
        <section>
          <${Field} label="Name" value=${name} placeholder="Morning check" onInput=${setName} required />
          <${Choice} label="Check" value=${source} shown=${sources[source]} onChange=${setSource}>
            ${Object.entries(sources).map(([key, text]) => html`<option value=${key}>${text}</option>`)}
          </${Choice}>
          ${source === "pullRequests" && html`<div class="row about">Checks GitHub PRs linked to threads this bot started. Requires a direct T3 Code connection and signed-in GitHub CLI.</div>`}
          <label class="row"><span>Every</span><input type="number" value=${interval} min="1" max="10080" required onInput=${(event) => setIntervalText(event.target.value)} /> minutes</label>
        </section>
        <small>${length > 60 ? "Use up to 60 characters for the name." : "Choose 1 to 10,080 whole minutes (one week)."}</small>`}
      <div class="round-actions">
        <button type="button" class="push large" onClick=${onClose}>Cancel</button>
        ${removing ? html`<button type="button" class="push large danger" onClick=${remove}>Delete Round</button>`
          : html`<button class="push large default" disabled=${!valid}>${round ? "Save Changes" : "Add Round"}</button>`}
      </div>
    </form>
  </${Dialog}>`;
}
