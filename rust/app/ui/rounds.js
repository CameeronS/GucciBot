import { html, useState } from "./preact.js";
import { act, usePlace } from "./app.js";
import { useArrivals } from "./arrivals.js";
import { Face } from "./face.js";
import { Activity, Dialog, Failed, Glide, Notice, taskRunners, useSend } from "./parts.js";
import { Icon } from "./icons.js";
import { Destination } from "./vault.js";
import { SkillInput } from "./skill-input.js";
import { cadence, Schedule, scheduleDraft, timing } from "./round-schedule.js";

const defaultAccess = { computer: null, publish: false, skipApproval: false, folder: null,
  mode: "bot", webSearch: false, allowSubagents: false, resume: false, retries: 0 };
const sources = { activity: "Recent activity", watched: "Watched threads", pullRequests: "Pull requests", usage: "Plan usage" };
const checks = { activity: "activity", watched: "threads", pullRequests: "pullRequest", usage: "usage" };
const outcomes = { completed: "check", partial: "dots", blocked: "lock", failed: "cross", cancelled: "stop", unverified: "warning" };
/** The messages of a run that goes as it should. Any other one shows as a problem. */
const routine = new RegExp("^(?:.+ (?:requested|finished|exited with code 0(?: · output truncated.*)?)|Permission allowed|Approval granted"
  + "|Continuing partial work .*|Marked quiet .*|Reported coverage: .*, 0 blocked, .*|Further diagnostics omitted\\.)$");
const unavailableBuild = "Tasks require a version of GucciBot that supports local runners.";
const timestamp = new Intl.DateTimeFormat([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const runTime = new Intl.DateTimeFormat([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" });

/** How long a run took, such as "48s" or "1m 12s". */
function took(started, finished) {
  const seconds = Math.round((finished - started) / 1000), minutes = Math.floor(seconds / 60);
  if (minutes >= 60) return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
  return minutes ? `${minutes}m ${seconds % 60}s` : seconds > 0 && `${seconds}s`;
}

export function Rounds({ view, bot, open, suspended, onClose }) {
  const { id, rounds = [], livesOn } = bot;
  const computer = usePlace(), running = (round) => view.runningRounds?.includes(round.id);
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
  const { place, isNew } = useArrivals(rounds.map((round) => round.id), id);
  return html`<section class="rounds" id="rounds" ref=${place} aria-label=${`${bot.name}’s rounds`}>
    <div class="rounds-heading">
      <h2>Rounds</h2>
      ${!livesOn && html`<button class="push default" onClick=${() => show({ add: true })}><${Icon} name="plus" size=${12} />Add Round</button>`}
      <p class="rounds-about">${livesOn ? `${bot.name}’s rounds run on ${livesOn}. To change them, join that computer under Settings → Devices.`
        : `${bot.name} runs these rounds while GucciBot is open and ${computer} is awake.`}</p>
    </div>
    <${Failed} />
    ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
    ${!rounds.length ? !livesOn && html`<div class="rounds-empty">
      <div class="dial" aria-hidden="true"><${Face} bot=${bot} size=${46} still /></div><h3>No rounds yet</h3>
      <p>Schedule a read-only check, a task or an installed skill.</p>
    </div>` : rounds.map((round) => {
      const busy = running(round);
      const pendingApproval = approvals.some((approval) =>
        approval.title === bot.name || (round.thread && approval.thread === round.thread));
      const waiting = bot.activity === "waiting" || view.waiting?.includes(bot.id) || pendingSecret || pendingApproval;
      return html`<${RoundCard} key=${round.id} round=${round} isNew=${isNew(round.id)} agents=${view.agents}
        busy=${busy} needsAttention=${busy && waiting} pendingSecret=${pendingSecret ? view.secret : null}
        pendingApproval=${pendingApproval} steps=${view.roundActivity?.[round.id] ?? []}
        id=${id} livesOn=${livesOn} edit=${() => show({ edit: round.id })} onPrompt=${jumpToPrompt} onOpenThread=${onClose} />`;
    })}
    ${!livesOn && dialog && (dialog.add || selected) && html`<${RoundDialog} suspended=${suspended} id=${id} round=${selected} agents=${view.agents}
      busy=${selected && running(selected)} onClose=${() => show(null)} />`}
  </section>`;
}

const Failures = ({ count }) => count > 0 && html`<span class="round-error">Failed runs: ${count}</span>`;

function RunHistory({ history, failures }) {
  return html`<section class="round-result run-history" aria-label="Run history">
    <div class="result-head"><strong>Run history</strong><${Failures} count=${failures} /></div>
    ${history.map(({ started, finished, outcome, report, diagnostics, steps, checkpoint }) => html`
      <details key=${started} data-outcome=${outcome}>
        <summary>
          <span class="run-mark"><${Icon} name=${outcomes[outcome] ?? "info"} size=${8.8} line=${2.6} /></span>
          <strong>${outcome}</strong>
          <time title=${`${runTime.format(started)} – ${runTime.format(finished)}`}>${timestamp.format(started)}</time>
          <span class="run-length">${took(started, finished)}</span>
          <${Icon} name="chevron" size=${10} />
        </summary>
        <div class="run-report">
          ${diagnostics?.map((message) => html`<p class=${`selectable diagnostic ${routine.test(message) ? "" : "problem"}`}>${message}</p>`)}
          ${report && html`<p class="selectable">${report}</p>`}
          ${checkpoint && html`<p class="selectable"><strong>Checkpoint</strong> · ${checkpoint}</p>`}
          ${!!steps?.length && html`<${Activity} steps=${steps} />`}
        </div>
      </details>`)}
  </section>`;
}

function RoundCard({ round, id, isNew, agents, busy, needsAttention, pendingSecret, pendingApproval, steps, livesOn, edit, onPrompt, onOpenThread }) {
  const target = { id, round: round.id };
  const task = round.source.task;
  const unavailable = !!task && !livesOn && !(agents && round.runner);
  const paused = round.paused && !busy;
  const toggle = paused ? "Resume" : "Pause";
  const state = needsAttention ? "needs-attention" : busy ? "running" : paused ? "paused" : "";
  return html`<article class=${`round-card ${state} ${isNew ? "new-row" : ""}`}>
    <div class="round-top">
      <div class="round-symbol"><${Icon} name=${task ? "task" : checks[round.source] ?? "activity"} size=${13.6} /></div>
      <div class="round-title">
        <h3>${round.name}</h3>
        <span>${task ? [round.runner, round.runIn === "thread" && "Separate thread"].filter(Boolean).join(" · ") : sources[round.source]}</span>
      </div>
      ${!livesOn && html`<input type="checkbox" role="switch" checked=${!round.paused} title=${toggle}
        aria-label=${`Active, ${round.name}`} disabled=${busy || (paused && unavailable)}
        onChange=${(event) => act("switchRound", { ...target, paused: !event.target.checked })} />`}
    </div>
    ${task && html`<p class="selectable round-task">${task}</p>`}
    ${round.vault && html`<${Destination} grant=${round.vault} />`}
    <div class="round-schedule">
      <${Icon} name=${paused ? "pause" : "clock"} size=${11} /><strong>${cadence(round)}</strong>
      <span role="status">${needsAttention ? "Needs attention" : busy ? "Running…" : paused ? "Paused" : livesOn ? `Runs on ${livesOn}` : `Next ${timestamp.format(round.next)}`}</span>
      ${round.thread && html`<button type="button" class="link round-thread" title="View round thread activity in chat" onClick=${onOpenThread}>
        <${Icon} name="chat" size=${11} />Open thread
      </button>`}
    </div>
    ${!livesOn && html`<div class="round-tools">
      <button class="push" disabled=${busy || unavailable} onClick=${() => act("runRound", target)}>
        <${Icon} name="play" size=${9.6} />Run Now
      </button>
      <button class="push" aria-label=${`Edit ${round.name}`} disabled=${busy} onClick=${edit}><${Icon} name="edit" size=${9.6} />Edit</button>
    </div>`}
    ${needsAttention && html`<div class="round-attention" role="alert">
      <${Icon} name="warning" size=${12} />
      <span>${pendingSecret ? `Waiting for ${pendingSecret.name} in the Vault.` : pendingApproval ? "Waiting for your approval to continue." : "Waiting for your response to continue."}</span>
      <button type="button" class="push default" onClick=${onPrompt}>${pendingSecret ? "Enter secret" : pendingApproval ? "Review approval" : "Open prompt"}</button>
    </div>`}
    ${busy && steps?.length > 0 && html`<${Activity} steps=${steps} />`}
    ${unavailable && html`<p class="round-error"><${Icon} name="warning" size=${11} />${agents ? "Edit this round to choose what runs it." : unavailableBuild}</p>`}
    ${round.history?.length ? html`<${RunHistory} history=${round.history} failures=${round.failures} />`
      : round.last != null && !(task && busy) && html`<div class="round-result">
      <div class="result-head"><strong>Last run</strong><time>${timestamp.format(round.last)}</time><${Failures} count=${round.failures} /></div>
      ${round.result && html`<p class="selectable">${round.result}</p>`}
    </div>`}
  </article>`;
}

function RoundDialog({ id, round, agents, busy, suspended, onClose }) {
  const [runner, setRunner] = useState(agents && (round?.runner ?? taskRunners[agents.runner] ?? null));
  const [removing, setRemoving] = useState(false);
  const [name, setName] = useState(round?.name ?? "");
  const [isTask, setIsTask] = useState(round ? !!round.source.task : true);
  const [task, setTask] = useState(round?.source.task ?? "");
  const [check, setCheck] = useState(typeof round?.source === "string" ? round.source : "activity");
  const [runIn, setRunIn] = useState(round?.runIn ?? "chat");
  const [draft, setDraft] = useState(() => scheduleDraft(round)), send = useSend();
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
    send(() => act("saveRound", {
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
    }), onClose);
  };
  const remove = () => send(() => act("removeRound", { id, round: round.id }), onClose);
  const field = (set) => (event) => set(event.target.value);
  const cancel = removing ? () => setRemoving(false) : onClose;
  return html`<${Dialog} label=${title} onClose=${cancel}>
    <form class=${removing ? "round-editor confirming" : "round-editor"} onSubmit=${isTask ? (event) => event.preventDefault() : save}>
      <div class="round-editor-head">
        <button class="tool" type="button" aria-label="Back" onClick=${cancel}><${Icon} name="chevron" size=${14} /></button>
        <h3>${title}</h3>
      </div>
      ${removing ? html`<p class="round-warning">“${round.name}” will stop running. This can’t be undone.</p>` : html`
        <div class="tabs" role="radiogroup" aria-label="Round type">
          <label><input type="radio" name="type" checked=${isTask} onChange=${() => setIsTask(true)} /><span><${Icon} name="task" size=${11} />Task or skill</span></label>
          <label><input type="radio" name="type" checked=${!isTask} onChange=${() => setIsTask(false)} /><span><${Icon} name="activity" size=${11} />Read-only check</span></label>
          <${Glide} to=":checked + span" />
        </div>
        <label class="round-field">Name<input value=${name} autofocus placeholder=${isTask ? "Daily pre-season check" : "Morning check"} onInput=${field(setName)} required /></label>
        <${Schedule} draft=${draft} value=${schedule} onChange=${setDraft} />
        ${isTask && agents && html`<label class="round-field">Run with<span class="round-choice"><select value=${runner ?? ""} onChange=${field(setRunner)}>
          ${!runner && html`<option value="" disabled>Choose what runs this task</option>`}
          ${Object.values(taskRunners).map((name) => html`<option value=${name}>${name}</option>`)}
        </select><${Icon} name="updown" size=${9.6} /></span></label>`}
        ${isTask ? html`<div class="round-field"><label for="round-task">Instruction</label>
          <${SkillInput} value=${task} project=${false} runner=${runner} onChange=${setTask} />
          <small>Uses this bot’s model, reasoning, permissions, Vault, and attached folders.</small>
        </div>` : html`
          <label class="round-field">Check<span class="round-choice"><select value=${check} onChange=${field(setCheck)}>
            ${Object.entries(sources).map(([key, text]) => html`<option value=${key}>${text}</option>`)}
          </select><${Icon} name="updown" size=${9.6} /></span></label>
          ${check === "usage" && html`<small>Alerts you when a Claude or Codex limit has 10% or less left.</small>`}
          ${check === "pullRequests" && html`<small>Checks GitHub PRs linked to threads this bot started.</small>`}`}
        ${isTask && html`<label class="round-toggle">
          <span>Run in a separate thread</span>
          <input type="checkbox" role="switch" checked=${runIn === "thread"} onChange=${(event) => setRunIn(event.target.checked ? "thread" : "chat")} />
        </label>`}
        ${isTask && !agents && html`<p class="round-consent" role="status">
          <${Icon} name="info" size=${12} /><span>${unavailableBuild}</span>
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
