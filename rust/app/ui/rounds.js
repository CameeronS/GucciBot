import { html, useState } from "./preact.js";
import { act } from "./app.js";
import { Activity, Dialog, Glide, Notice, taskRunners } from "./parts.js";
import { Icon } from "./icons.js";
import { Destination } from "./vault.js";
import { SkillInput } from "./skill-input.js";
import { cadence, Schedule, scheduleDraft, timing } from "./round-schedule.js";

const defaultAccess = { computer: null, publish: false, skipApproval: false, folder: null,
  mode: "bot", webSearch: false, allowSubagents: false, resume: false, retries: 0 };
const sources = { activity: "Recent activity", watched: "Watched threads", pullRequests: "Pull requests", usage: "Plan usage" };
const unavailableBuild = "Tasks require a version of GucciBot that supports local runners.";
const timestamp = new Intl.DateTimeFormat([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const runTime = new Intl.DateTimeFormat([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" });

export function Rounds({ view, bot, open, suspended, onSettings, onClose }) {
  const { id, rounds = [], away } = bot;
  const running = (round) => view.runningRounds?.includes(round.id);
  const pendingSecret = view.secret?.bot === bot.id;
  const approvals = view.agents?.approvals ?? [];
  const jumpToPrompt = () => {
    onClose();
    requestAnimationFrame(() => {
      const target = document.querySelector(".approval input, .approval button, .approval");
      target?.scrollIntoView({ block: "nearest" });
      target?.focus?.({ preventScroll: true });
    });
  };
  const [dialog, show] = useState(() => open === "roundAdd" ? { add: true }
    : open === "roundEdit" && rounds.length ? { edit: rounds[0].id } : null);
  const selected = dialog && rounds.find((round) => round.id === dialog.edit);
  return html`<section class="rounds" id="rounds" aria-label=${`${bot.name}’s rounds`}>
    <div class="rounds-heading">
      <h2>Rounds</h2>
      ${!away && html`<button class="push default" onClick=${() => show({ add: true })}><${Icon} name="plus" size=${12} />Add Round</button>`}
    </div>
    <p class="rounds-about">${away ? `Manage ${bot.name}’s rounds on its home computer.`
      : `${bot.name} runs these rounds while GucciBot is open and this computer is awake.`}</p>
    ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
    ${!rounds.length ? !away && html`<div class="rounds-empty">
      <${Icon} name="rounds" size=${21} /><h3>No rounds yet</h3>
      <p>Schedule a read-only check, a task or an installed skill.</p>
    </div>` : rounds.map((round) => {
      const busy = running(round);
      const pendingApproval = approvals.some((approval) =>
        approval.title === bot.name || (round.thread && approval.thread === round.thread));
      const waiting = bot.activity === "waiting" || view.waiting?.includes(bot.id) || pendingSecret || pendingApproval;
      return html`<${RoundCard} key=${round.id} round=${round} agents=${view.agents}
        busy=${busy} needsAttention=${busy && waiting} pendingSecret=${pendingSecret ? view.secret : null}
        pendingApproval=${pendingApproval} steps=${view.roundActivity?.[round.id] ?? []}
        id=${id} away=${away} edit=${() => show({ edit: round.id })} onPrompt=${jumpToPrompt} onOpenThread=${onClose} />`;
    })}
    ${!away && dialog && (dialog.add || selected) && html`<${RoundDialog} suspended=${suspended} onSettings=${onSettings} id=${id} round=${selected} agents=${view.agents}
      busy=${selected && running(selected)} onClose=${() => show(null)} />`}
  </section>`;
}

function RunHistory({ history, failures }) {
  return html`<section class="round-result run-history" aria-label="Run history">
    <div>Run history ${failures > 0 && html`<span class="round-error">Failed runs: ${failures}</span>`}</div>
    ${history.map(({ started, finished, outcome, report, diagnostics, steps, checkpoint }, index) => html`
      <details key=${started} open=${index === 0}>
        <summary>
          <strong class=${["failed", "blocked"].includes(outcome) ? "round-error" : ""}>${outcome}</strong>
          <time>${runTime.format(started)}</time> – <time>${runTime.format(finished)}</time>
        </summary>
        ${diagnostics?.map((message) => html`<p class="selectable">${message}</p>`)}
        ${report && html`<p class="selectable">${report}</p>`}
        ${checkpoint && html`<p class="selectable"><strong>Checkpoint</strong> · ${checkpoint}</p>`}
        ${!!steps?.length && html`<${Activity} steps=${steps} />`}
      </details>`)}
  </section>`;
}

function RoundCard({ round, id, agents, busy, needsAttention, pendingSecret, pendingApproval, steps, away, edit, onPrompt, onOpenThread }) {
  const target = { id, round: round.id };
  const task = round.source.task;
  const runner = taskRunners[agents?.runner];
  const unavailable = !!task && !away && (!runner || round.runner !== runner);
  const paused = round.paused && !busy;
  const toggle = paused ? "Resume" : "Pause";
  return html`<article class=${`round-card ${needsAttention ? "needs-attention" : ""}`}>
    <div class="round-top">
      <div class=${task ? "round-symbol task" : "round-symbol"}><${Icon} name=${task ? "task" : "activity"} size=${13} /></div>
      <div class="round-title">
        <h3>${round.name}</h3>
        <span>${task ? [round.runner, round.runIn === "thread" && "Separate thread"].filter(Boolean).join(" · ") : sources[round.source]}</span>
      </div>
      ${!away && html`<input type="checkbox" role="switch" checked=${!round.paused} title=${toggle}
        aria-label=${`Active, ${round.name}`} disabled=${busy || (paused && unavailable)}
        onChange=${(event) => act("switchRound", { ...target, paused: !event.target.checked })} />`}
    </div>
    ${task && html`<p class="selectable round-task">${task}</p>`}
    ${round.vault && html`<${Destination} grant=${round.vault} />`}
    <div class="round-schedule">
      <${Icon} name="rounds" size=${11} /><strong>${cadence(round)}</strong>
      ${needsAttention ? html`<span role="status" class="round-pill attention">Needs attention</span>`
        : busy ? html`<span role="status" class="round-pill running">Running…</span>`
        : html`<span role="status" class=${paused ? "paused" : ""}>${paused ? "Paused" : `Next ${timestamp.format(round.next)}`}</span>`}
      ${round.thread && html`<button type="button" class="link round-thread" title="View round thread activity in chat" onClick=${onOpenThread}>
        <${Icon} name="chat" size=${11} />Open thread
      </button>`}
    </div>
    ${!away && html`<div class="round-tools">
      <button disabled=${busy || unavailable} onClick=${() => act("runRound", target)}>
        <${Icon} name="play" size=${10} />Run Now
      </button>
      <button aria-label=${`Edit ${round.name}`} disabled=${busy} onClick=${edit}><${Icon} name="compose" size=${11} />Edit</button>
    </div>`}
    ${needsAttention && html`<div class="round-attention" role="alert">
      <${Icon} name="warning" size=${12} />
      <span>${pendingSecret ? `Waiting for ${pendingSecret.name} in the Vault.` : pendingApproval ? "Waiting for your approval to continue." : "Waiting for your response to continue."}</span>
      <button type="button" class="push default" onClick=${onPrompt}>${pendingSecret ? "Enter secret" : pendingApproval ? "Review approval" : "Open prompt"}</button>
    </div>`}
    ${busy && steps?.length > 0 && html`<${Activity} steps=${steps} />`}
    ${unavailable && html`<p class="round-error">${agents ? `Choose ${round.runner} in Settings or edit the task to change its runner.` : unavailableBuild}</p>`}
    ${round.history?.length ? html`<${RunHistory} history=${round.history} failures=${round.failures} />`
      : round.last != null && !(task && busy) && html`<div class="round-result">
      <div>Last run <time>${timestamp.format(round.last)}</time>
        ${round.failures > 0 && html`<span class="round-error">Failed runs: ${round.failures}</span>`}</div>
      ${round.result && html`<p class="selectable">${round.result}</p>`}
    </div>`}
  </article>`;
}

function RoundDialog({ id, round, agents, busy, suspended, onSettings, onClose }) {
  const runner = taskRunners[agents?.runner];
  const [removing, setRemoving] = useState(false);
  const [name, setName] = useState(round?.name ?? "");
  const [isTask, setIsTask] = useState(round ? !!round.source.task : true);
  const [task, setTask] = useState(round?.source.task ?? "");
  const [check, setCheck] = useState(typeof round?.source === "string" ? round.source : "activity");
  const [runIn, setRunIn] = useState(round?.runIn ?? "chat");
  const [draft, setDraft] = useState(() => scheduleDraft(round));
  if (suspended) return null;
  const schedule = timing(draft);
  const length = Array.from(name.trim()).length;
  const taskLength = Array.from(task.trim()).length;
  const valid = !busy && length > 0 && length <= 60 && schedule
    && (!isTask || (taskLength > 0 && taskLength <= 4000 && runner));
  const hint = length > 60 ? "Use up to 60 characters for the name."
    : isTask && taskLength > 4000 ? "Use up to 4,000 characters for the instructions."
    : "";
  const title = removing ? "Delete Round?" : round ? "Edit Round" : "Add Round";
  const save = (event) => {
    event.preventDefault();
    if (removing || !valid) return;
    const source = isTask ? { task: task.trim() } : check;
    const access = isTask
      ? { ...defaultAccess, ...round?.access, webSearch: runner === "Codex" }
      : defaultAccess;
    act("saveRound", {
      id,
      round: round?.id ?? null,
      name: name.trim(),
      source,
      threads: isTask ? (round?.threads ?? "none") : "none",
      ...schedule,
      runIn: isTask ? runIn : "chat",
      access,
      vault: isTask ? (round?.vault ?? null) : null,
      consent: isTask ? runner : null,
    });
    onClose();
  };
  const remove = () => {
    act("removeRound", { id, round: round.id });
    onClose();
  };
  const field = (set) => (event) => set(event.target.value);
  const cancel = removing ? () => setRemoving(false) : onClose;
  return html`<${Dialog} label=${title} onClose=${cancel}>
    <form class=${removing ? "round-editor confirming" : "round-editor"} onSubmit=${isTask ? (event) => event.preventDefault() : save}>
      <div class="round-editor-head">
        <button class="tool" type="button" aria-label="Back" onClick=${cancel}><${Icon} name="chevron" size=${14} /></button>
        <h3>${title}</h3>
      </div>
      ${removing ? html`<p>“${round.name}” will stop running. This can’t be undone.</p>` : html`
        <div class="tabs" role="radiogroup" aria-label="Round type">
          <label><input type="radio" name="type" checked=${isTask} onChange=${() => setIsTask(true)} /><span><${Icon} name="task" size=${10} />Task or skill</span></label>
          <label><input type="radio" name="type" checked=${!isTask} onChange=${() => setIsTask(false)} /><span><${Icon} name="activity" size=${10} />Read-only check</span></label>
          <${Glide} to=":checked + span" />
        </div>
        <label class="round-field">Name<input value=${name} autofocus placeholder=${isTask ? "Daily pre-season check" : "Morning check"} onInput=${field(setName)} required /></label>
        <${Schedule} draft=${draft} value=${schedule} onChange=${setDraft} />
        ${isTask ? html`<div class="round-field"><label for="round-task">Instruction</label>
          <${SkillInput} value=${task} project=${false} runner=${runner} onChange=${setTask} />
          <small>Uses this bot’s model, reasoning, permissions, Vault, and attached folders.</small>
        </div>` : html`
          <label class="round-field">Check<span class="round-choice"><select value=${check} onChange=${field(setCheck)}>
            ${Object.entries(sources).map(([key, text]) => html`<option value=${key}>${text}</option>`)}
          </select><${Icon} name="down" size=${10} /></span></label>
          ${check === "usage" && html`<small>Alerts you when a Claude or Codex limit has 10% or less left.</small>`}
          ${check === "pullRequests" && html`<small>Checks GitHub PRs linked to threads this bot started.</small>`}`}
        ${isTask && html`<label class="round-toggle">
          <span>Run in a separate thread</span>
          <input type="checkbox" checked=${runIn === "thread"} onChange=${(event) => setRunIn(event.target.checked ? "thread" : "chat")} />
        </label>`}
        ${isTask && !runner && html`<p class="round-consent" role="status">
          ${agents ? "Choose Claude Code, Codex or Gemini (Antigravity) under “Run bots with” to run tasks locally." : unavailableBuild}
          ${agents && html`<button type="button" class="push" onClick=${onSettings}>Settings</button>`}
        </p>`}`}
      ${hint && !removing && html`<small class="round-error" role="alert">${hint}</small>`}
      ${busy && html`<small role="status">Wait for this run to finish.</small>`}
      <div class="round-actions">
        ${round && !removing && html`<button type="button" class="remove-round" disabled=${busy} onClick=${() => setRemoving(true)}>Delete Round</button>`}
        <button type="button" class="push" onClick=${cancel}>Cancel</button>
        ${removing ? html`<button type="button" class="push danger" disabled=${busy} onClick=${remove}>Delete Round</button>`
          : html`<button type=${isTask ? "button" : "submit"} onClick=${isTask ? save : null}
              class="push default" disabled=${!valid}>${round ? "Save Changes" : isTask ? "Schedule Round" : "Add Round"}</button>`}
      </div>
    </form>
  </${Dialog}>`;
}
