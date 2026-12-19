import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, openWindow } from "./app.js";
import { Choice, Dialog, Field, Notice } from "./parts.js";
import { Icon } from "./icons.js";

const sources = { activity: "Recent activity", watched: "Watched threads", pullRequests: "Pull requests" };
const taskRunners = { claude: "Claude Code", codex: "Codex" };
const unavailableBuild = "Tasks require a version of T3Bot that supports local Claude Code or Codex.";
const timestamp = new Intl.DateTimeFormat([], { dateStyle: "medium", timeStyle: "short" });

function cadence(minutes) {
  const [size, unit] = minutes % 1440 === 0 ? [1440, "day"] : minutes % 60 === 0 ? [60, "hour"] : [1, "minute"];
  return minutes === size ? `Every ${unit}` : `Every ${minutes / size} ${unit}s`;
}

export function Rounds({ view, bot, open, onClose }) {
  const { id, rounds = [], away } = bot;
  const runner = taskRunners[view.agents?.runner];
  const running = (round) => view.runningRounds?.includes(round.id);
  const close = useRef();
  useLayoutEffect(() => close.current.focus({ preventScroll: true }), []);
  const [dialog, show] = useState(() => open === "roundAdd" ? { add: true }
    : open === "roundEdit" && rounds.length ? { edit: rounds[0].id } : null);
  const dismiss = () => show(null);
  const selected = dialog && rounds.find((round) => round.id === (dialog.edit ?? dialog.remove));
  return html`<section class="rules rounds" id="rounds" aria-label=${`${bot.name}’s rounds`}>
    <div class="rules-head">
      <div><h2>Rounds</h2><p>Schedule read-only checks or give ${bot.name} a recurring task. Rounds run while T3Bot is open and the computer is awake.</p></div>
      <button ref=${close} class="tool" aria-label="Close Rounds" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
    </div>
    ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
    ${away ? html`<p class="empty">Manage ${bot.name}’s rounds on its home computer.</p>`
      : html`<div><button class="push large default" onClick=${() => show({ add: true })}>Add Round</button></div>`}
    ${!rounds.length ? !away && html`<p class="empty">No rounds yet. Check for updates or run a task or skill on a schedule.</p>`
      : html`<ul>${rounds.map((round) => {
        const target = { id, round: round.id };
        const task = round.source.task;
        const busy = running(round);
        const unavailable = !!task && !away && (!runner || round.runner !== runner);
        return html`<li key=${round.id} class=${round.paused && !busy ? "off" : ""}><div>
          <strong class="rule-text">${round.name}</strong>
          <span>${task ? `Unattended task · ${round.runner}` : sources[round.source]} · ${cadence(round.minutes)}</span>
          ${task && html`<p class="selectable round-task">${task}</p>`}
          <small role="status">${busy ? "Running…" : round.paused ? "Paused" : `Next · ${timestamp.format(round.next)}`}</small>
          ${!(task && busy) && html`
            <small>${round.last == null ? "No runs yet" : `Last run · ${timestamp.format(round.last)}`}</small>
            ${round.result && html`<p class="selectable">${round.result}</p>`}
            ${round.failures > 0 && html`<span class="failures">Failed runs: ${round.failures}</span>`}`}
          ${unavailable && html`<small>${view.agents ? `Choose ${round.runner} in Settings or edit the task to change its runner.` : unavailableBuild}</small>`}
          ${!away && html`<div class="round-actions">
            <button class="push large" disabled=${busy || unavailable} onClick=${() => act("runRound", target)}>Run Now</button>
            <button class="push large" disabled=${busy || (round.paused && unavailable)} onClick=${() => act("switchRound", { ...target, paused: !round.paused })}>${round.paused && !busy ? "Resume" : "Pause"}</button>
            <button class="push large" disabled=${busy} onClick=${() => show({ edit: round.id })}>Edit</button>
            <button class="push large danger" disabled=${busy} onClick=${() => show({ remove: round.id })}>Delete</button>
          </div>`}
        </div></li>`;
      })}</ul>`}
    ${!away && dialog && (dialog.add || selected) && html`<${RoundDialog} id=${id} round=${selected} agents=${view.agents}
      busy=${selected && running(selected)} removing=${dialog.remove != null} onClose=${dismiss} />`}
  </section>`;
}

function RoundDialog({ id, round, agents, busy, removing, onClose }) {
  const runner = taskRunners[agents?.runner];
  const [name, setName] = useState(round?.name ?? "");
  const [isTask, setIsTask] = useState(!!round?.source.task);
  const [task, setTask] = useState(round?.source.task ?? "");
  const [check, setCheck] = useState(typeof round?.source === "string" ? round.source : "activity");
  const [consent, setConsent] = useState(null);
  const [interval, setIntervalText] = useState(String(round?.minutes ?? 60));
  const minutes = Number(interval);
  const length = Array.from(name.trim()).length;
  const taskLength = Array.from(task.trim()).length;
  const validInterval = Number.isInteger(minutes) && minutes >= 1 && minutes <= 10080;
  const valid = !busy && length > 0 && length <= 60 && validInterval
    && (!isTask || (taskLength > 0 && taskLength <= 4000 && runner && consent === runner));
  const hint = length > 60 ? "Use up to 60 characters for the name."
    : isTask && taskLength > 4000 ? "Use up to 4,000 characters for the instructions."
    : isTask && validInterval && minutes < 1440 ? `Up to ${Math.ceil(1440 / minutes).toLocaleString()} scheduled runs per day.`
    : "Choose 1 to 10,080 whole minutes (one week).";
  const title = removing ? "Delete Round?" : round ? "Edit Round" : "Add Round";
  const save = (event) => {
    event.preventDefault();
    if (removing || !valid) return;
    const source = isTask ? { task: task.trim() } : check;
    act("saveRound", { id, round: round?.id ?? null, name: name.trim(), source, minutes, consent: isTask ? consent : null });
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
        <div class="tabs" role="radiogroup" aria-label="Round type" onInput=${() => setConsent(null)}>
          <label><input type="radio" name="type" checked=${!isTask} onChange=${() => setIsTask(false)} /><span>Read-only check</span></label>
          <label><input type="radio" name="type" checked=${isTask} onChange=${() => setIsTask(true)} /><span>Task or skill</span></label>
        </div>
        <section onInput=${() => setConsent(null)}>
          <${Field} label="Name" value=${name} placeholder=${isTask ? "Janitor" : "Morning check"} onInput=${setName} required />
          ${isTask ? html`<label class="row round-instructions">Instructions
            <textarea rows="3" required value=${task} placeholder="Run the free-disk-space skill and report how much space you reclaimed."
              onInput=${(event) => setTask(event.target.value)} />
          </label>` : html`
            <${Choice} label="Check" value=${check} shown=${sources[check]} onChange=${setCheck}>
              ${Object.entries(sources).map(([key, text]) => html`<option value=${key}>${text}</option>`)}
            </${Choice}>
            ${check === "pullRequests" && html`<div class="row about">Checks GitHub PRs linked to threads this bot started. Requires a direct T3 Code connection and signed-in GitHub CLI.</div>`}`}
          <label class="row"><span>Every</span><input type="number" value=${interval} min="1" max="10080" required onInput=${(event) => setIntervalText(event.target.value)} /> minutes</label>
        </section>
        <small role="status">${hint}</small>
        ${isTask && html`<div class="round-warning" id="task-warning">
          <strong>Tasks can change or delete files unattended.</strong>
          Each run counts toward your usage. Saving grants no command permissions. Errors or approval requests stop the run and pause the round.
          ${runner === "Codex" && "Codex can’t run shell commands in T3Bot. "}Keep T3Bot open and your computer awake. T3Bot skips missed runs.
        </div>
        ${runner ? html`<label class="round-consent"><input type="checkbox" required checked=${consent === runner} aria-describedby="task-warning"
          onChange=${(event) => setConsent(event.target.checked ? runner : null)} />Allow unattended runs with local ${runner}.</label>`
          : html`<p class="round-consent" role="status">
            ${agents ? "Choose Claude Code or Codex under “Run bots with” to run tasks locally." : unavailableBuild}
            ${agents && html`<button type="button" class="push" onClick=${() => openWindow("settings")}>Settings</button>`}
          </p>`}`}`}
      ${busy && html`<small role="status">Wait for this run to finish.</small>`}
      <div class="round-actions">
        <button type="button" class="push large" onClick=${onClose}>Cancel</button>
        ${removing ? html`<button type="button" class="push large danger" disabled=${busy} onClick=${remove}>Delete Round</button>`
          : html`<button class="push large default" disabled=${!valid}>${round ? "Save Changes" : "Add Round"}</button>`}
      </div>
    </form>
  </${Dialog}>`;
}
