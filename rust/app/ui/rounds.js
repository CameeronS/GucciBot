import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, vaultGrants } from "./app.js";
import { Activity, ComputerChoice, computerName, Dialog, Notice, taskRunners } from "./parts.js";
import { Icon } from "./icons.js";
import { Destination } from "./vault.js";
import { SkillInput } from "./skill-input.js";

const defaultAccess = { computer: null, publish: false, skipApproval: false, folder: null,
  mode: "bot", webSearch: false, allowSubagents: false, resume: false, retries: 0 };
const sources = { activity: "Recent activity", watched: "Watched threads", pullRequests: "Pull requests", usage: "Plan usage" };
const threadAccess = {
  none: { name: "No access" },
  read: { name: "Read threads", can: "read my T3 Code threads", short: "Reads threads" },
  continue: {
    name: "Read threads and continue stopped ones",
    can: "read my T3 Code threads and continue ones that stopped with an error",
    short: "Continues threads",
  },
};
const unavailableBuild = "Tasks require a version of GucciBot that supports local runners.";
const timestamp = new Intl.DateTimeFormat([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const runTime = new Intl.DateTimeFormat([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" });
const units = { minute: 1, hour: 60, day: 1440 };
const unitOf = (minutes) => minutes % 1440 === 0 ? "day" : minutes % 60 === 0 ? "hour" : "minute";
const plural = (unit, count) => count === 1 ? unit : `${unit}s`;

function cadence({ minutes, weekday }) {
  if (weekday) return `Every ${weekday} at 9:00 AM`;
  const unit = unitOf(minutes), count = minutes / units[unit];
  return count === 1 ? `Every ${unit}` : `Every ${count} ${unit}s`;
}

export function Rounds({ view, bot, open, suspended, onSettings, onVault, onClose }) {
  const { id, rounds = [], away } = bot;
  const team = view.groups.some((group) => group.id === bot.group && group.isTeam);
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
  const close = useRef();
  useLayoutEffect(() => { if (!suspended) close.current.focus({ preventScroll: true }); }, [suspended]);
  const [dialog, show] = useState(() => open === "roundAdd" ? { add: true }
    : open === "roundEdit" && rounds.length ? { edit: rounds[0].id } : null);
  const selected = dialog && rounds.find((round) => round.id === dialog.edit);
  return html`<section class="rounds" id="rounds" aria-label=${`${bot.name}’s rounds`}>
    <div class="rounds-heading">
      <h2>Rounds</h2>
      ${!away && html`<button class="push default" onClick=${() => show({ add: true })}><${Icon} name="plus" size=${12} />Add Round</button>`}
      <button ref=${close} class="tool" aria-label="Close Rounds" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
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
    ${!away && dialog && (dialog.add || selected) && html`<${RoundDialog} team=${team} suspended=${suspended} onSettings=${onSettings} onVault=${onVault} inherited=${bot.computer ?? view.agents?.computer} id=${id} round=${selected} agents=${view.agents}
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
        <span>${task ? ["Unattended task", round.runner, round.runIn === "thread" && "Background thread", round.access?.mode === "project" && "Project",
        round.access?.webSearch && "Live web search", round.access?.allowSubagents && "Read-only subagents", round.access?.computer ? computerName(round.access.computer) : "Bot permissions",
        round.access?.publish && "Publishing allowed", round.access?.skipApproval && "Stops if approval is needed", threadAccess[round.threads]?.short, round.vault && "Uses Vault"].filter(Boolean).join(" · ") : `Read-only · ${sources[round.source]}`}</span>
      </div>
      ${!away && html`<div class="round-tools">
        <button class="run-now" disabled=${busy || unavailable} onClick=${() => act("runRound", target)}>
          <${Icon} name="play" size=${10} />Run Now
        </button>
        <button class="tool" title=${toggle} aria-label=${`${toggle} ${round.name}`} disabled=${busy || (paused && unavailable)}
          onClick=${() => act("switchRound", { ...target, paused: !round.paused })}>
          ${paused ? "Resume" : html`<${Icon} name="pause" size=${11} />`}
        </button>
        <button class="tool" title="Edit round" aria-label=${`Edit ${round.name}`} disabled=${busy} onClick=${edit}><${Icon} name="compose" size=${12} /></button>
      </div>`}
    </div>
    ${task && html`<p class="selectable round-task">${task}</p>`}
    ${round.vault && html`<${Destination} grant=${round.vault} />`}
    <div class="round-schedule">
      <${Icon} name="rounds" size=${10} /><strong>${cadence(round)}</strong>
      ${needsAttention ? html`<span role="status" class="round-pill attention">Needs attention</span>`
        : busy ? html`<span role="status" class="round-pill running">Running…</span>`
        : html`<span role="status" class=${paused ? "paused" : ""}>${paused ? "Paused" : `Next ${timestamp.format(round.next)}`}</span>`}
      ${round.thread && html`<button type="button" class="link round-thread" title="View round thread activity in chat" onClick=${onOpenThread}>
        <${Icon} name="chat" size=${11} />Open thread
      </button>`}
    </div>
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

function RoundDialog({ team, inherited, id, round, agents, busy, suspended, onSettings, onVault, onClose }) {
  const runner = taskRunners[agents?.runner];
  const [removing, setRemoving] = useState(false);
  const [name, setName] = useState(round?.name ?? "");
  const [isTask, setIsTask] = useState(!!round?.source.task);
  const [task, setTask] = useState(round?.source.task ?? "");
  const [check, setCheck] = useState(typeof round?.source === "string" ? round.source : "activity");
  const [access, setAccess] = useState({ ...defaultAccess, ...round?.access });
  const [runIn, setRunIn] = useState(round?.runIn ?? "chat");
  const [threads, setThreads] = useState(round?.threads ?? "none");
  const [fetchRequest, setUseVault] = useState(!!round?.vault);
  const canFetch = team || !!round?.vault;
  const useVault = canFetch && fetchRequest;
  const [destination, setDestination] = useState(round?.vault ?? null);
  const [available, setAvailable] = useState(null);
  const [vaultError, setVaultError] = useState("");
  useEffect(() => {
    if (!useVault || !isTask || suspended) { setAvailable(null); return; }
    let active = true;
    setAvailable(null);
    setVaultError("");
    vaultGrants(id).then((items) => { if (active) setAvailable(items); },
      () => { if (active) setVaultError("Couldn’t open the Vault."); });
    return () => { active = false; };
  }, [id, useVault, isTask, suspended]);
  const mode = access.computer ?? inherited;
  const [unit, setUnit] = useState(unitOf(round?.minutes ?? 60));
  const [amount, setAmount] = useState(String((round?.minutes ?? 60) / units[unit]));
  if (suspended) return null;
  const minutes = Number(amount) * units[unit];
  const length = Array.from(name.trim()).length;
  const taskLength = Array.from(task.trim()).length;
  const validInterval = Number.isInteger(Number(amount)) && minutes >= 1 && minutes <= 10080;
  const selected = available?.find((grant) => grant.id === destination?.id && grant.name === destination.name
    && grant.url === destination.url && grant.auth === destination.auth);
  const folder = access.folder?.trim() || null;
  const validFolder = !folder || (navigator.platform.startsWith("Win")
    ? /^(?:[A-Za-z]:[\\/]|[\\/]{2}[^\\/]+[\\/][^\\/]+)/.test(folder) : folder.startsWith("/"));
  const webSearch = runner === "Codex" && access.webSearch;
  const project = access.mode === "project";
  const projectError = project && runner !== "Codex" ? "Project mode requires Codex. Change the runner in Settings or choose Bot mode."
    : project && !folder ? "Enter a starting folder for Project mode in Advanced settings." : "";
  const maintenance = /(?:^|\s)[/$]?(?:pstack:)?maintain-verification-skill\b/i.test(task);
  const valid = !busy && length > 0 && length <= 60 && validInterval
    && (!isTask || (!projectError && validFolder && taskLength > 0 && taskLength <= 4000 && runner && (!useVault || selected)));
  const hint = length > 60 ? "Use up to 60 characters for the name."
    : isTask && taskLength > 4000 ? "Use up to 4,000 characters for the instructions."
    : !validInterval ? "Choose a whole number from one minute to seven days."
    : isTask && round?.weekday && minutes === round.minutes ? `${round.weekday} at 9:00 AM`
    : isTask && minutes < 1440 ? `Up to ${Math.ceil(1440 / minutes).toLocaleString()} runs/day` : "";
  const title = removing ? "Delete Round?" : round ? "Edit Round" : "Add Round";
  const save = (event) => {
    event.preventDefault();
    if (removing || !valid) return;
    const source = isTask ? { task: task.trim() } : check;
    act("saveRound", { id, round: round?.id ?? null, name: name.trim(), source, threads: isTask ? threads : "none", minutes,
      runIn: isTask ? runIn : "chat",
      access: isTask ? { ...access, folder, webSearch, allowSubagents: project && access.allowSubagents } : defaultAccess,
      vault: isTask && useVault ? selected : null, consent: isTask ? runner : null });
    onClose();
  };
  const remove = () => {
    act("removeRound", { id, round: round.id });
    onClose();
  };
  const updateAccess = (patch) => setAccess({ ...access, ...patch });
  const field = (set) => (event) => set(event.target.value);
  const cancel = removing ? () => setRemoving(false) : onClose;
  return html`<${Dialog} label=${title} onClose=${cancel}>
    <form class="round-editor" onSubmit=${isTask ? (event) => event.preventDefault() : save}>
      <h3>${title}</h3>
      ${removing ? html`<p>“${round.name}” will stop running. This can’t be undone.</p>` : html`
        <div class="tabs" role="radiogroup" aria-label="Round type">
          <label><input type="radio" name="type" checked=${!isTask} onChange=${() => setIsTask(false)} /><span><${Icon} name="activity" size=${10} />Read-only check</span></label>
          <label><input type="radio" name="type" checked=${isTask} onChange=${() => setIsTask(true)} /><span><${Icon} name="task" size=${10} />Task or skill</span></label>
        </div>
        <label class="round-field">Name<input value=${name} placeholder=${isTask ? "Morning briefing" : "Morning check"} onInput=${field(setName)} required /></label>
        ${isTask ? html`<div class="round-field"><label for="round-task">Instructions</label>
          <${SkillInput} value=${task} project=${project} runner=${runner} onChange=${setTask} />
        </div>` : html`
          <label class="round-field">Check<span class="round-choice"><select value=${check} onChange=${field(setCheck)}>
            ${Object.entries(sources).map(([key, text]) => html`<option value=${key}>${text}</option>`)}
          </select><${Icon} name="down" size=${10} /></span></label>
          ${check === "usage" && html`<small>Alerts you when a Claude or Codex limit has 10% or less left. Uses the latest report T3 Code saved on this computer.</small>`}
          ${check === "pullRequests" && html`<small>Checks GitHub PRs linked to threads this bot started. Requires a direct T3 Code connection and signed-in GitHub CLI.</small>`}`}
        <div class="round-interval">
          <label for="round-count">Repeat every</label>
          <input id="round-count" type="number" value=${amount} min="1" max=${10080 / units[unit]} required onInput=${field(setAmount)} />
          <span class="round-choice"><select aria-label="Interval unit" value=${unit} onChange=${field(setUnit)}>
            ${Object.keys(units).map((u) => html`<option value=${u}>${plural(u, Number(amount))}</option>`)}
          </select><${Icon} name="down" size=${10} /></span>
          <small role="status">${hint}</small>
        </div>
        ${isTask && html`<label class="round-field">Run in<span class="round-choice"><select value=${runIn} onChange=${field(setRunIn)}>
          <option value="chat">Main chat</option>
          <option value="thread">Background thread</option>
        </select><${Icon} name="down" size=${10} /></span>
          <small>${runIn === "thread" ? "Runs in a persistent background thread to keep the main chat clean." : "Posts updates and runs in this bot’s main chat."}</small>
        </label>`}
        ${isTask && html`<details class="round-advanced">
          <summary><${Icon} name="sliders" size=${12} />Advanced settings<${Icon} name="down" size=${10} /></summary>
          <div class="round-options">
            ${agents && html`<div class="task-access">
              <${ComputerChoice} label="Task permissions" agents=${agents} computer=${access.computer}
                inherit=${{ from: "bot", mode: inherited }} onChange=${(computer) => updateAccess({ computer })} />
              <label class="round-field">Run mode<span class="round-choice">
                <select value=${access.mode} onChange=${(event) => updateAccess({ mode: event.target.value, allowSubagents: false })}>
                  <option value="bot">Bot</option><option value="project" disabled=${runner !== "Codex"}>Project (Codex only)</option>
                </select><${Icon} name="down" size=${10} />
              </span></label>
              <label class="round-field">Starting folder ${project ? "(required)" : "(optional)"}
                <input value=${access.folder ?? ""} placeholder="Absolute path" onInput=${(event) => updateAccess({ folder: event.target.value })} />
              </label>
              ${!validFolder && html`<small class="round-error" role="alert">Enter an absolute path.</small>`}
              <small>Use an existing folder on this computer. Managed commands start here and can still access other folders.</small>
              ${project && html`<label class="round-consent"><input type="checkbox" checked=${access.allowSubagents}
                onChange=${(event) => updateAccess({ allowSubagents: event.target.checked })} />Allow read-only subagents</label>
              ${project && html`<small>Project mode reads matching local skills at run time. Use a trusted folder. Reviewers receive excerpts only and use your provider plan.</small>`}`}
              ${runner === "Codex" && html`<label class="round-consent"><input type="checkbox" checked=${webSearch}
                onChange=${(event) => updateAccess({ webSearch: event.target.checked })} />Allow live web search</label>
                <small>Codex can send queries based on task instructions and private context to external search providers without asking.</small>`}
              <label class="round-consent"><input type="checkbox" checked=${access.resume}
                onChange=${(event) => updateAccess({ resume: event.target.checked })} />Resume from the last partial checkpoint on the next run</label>
              <label class="round-field">Startup retries<span class="round-choice">
                <select value=${access.retries} onChange=${(event) => updateAccess({ retries: Number(event.target.value) })}>
                  <option value="0">None</option><option value="1">Once</option><option value="2">Twice</option>
                </select><${Icon} name="down" size=${10} />
              </span></label>
              <small>Only retries safe startup interruptions before work begins.</small>
              <label class="round-consent"><input type="checkbox" checked=${access.publish}
                onChange=${(event) => updateAccess({ publish: event.target.checked })} />Allow publishing without approval</label>
              <small>Applies to recognized commands. Read-only and Ask first rules still apply.</small>
              <label class="round-consent"><input type="checkbox" checked=${access.skipApproval}
                onChange=${(event) => updateAccess({ skipApproval: event.target.checked })} />Stop if approval is needed</label>
              <small>Otherwise, the run waits up to an hour for you.</small>
            </div>`}
            ${canFetch && html`<div class="round-vault">
              <label class="round-consent"><input type="checkbox" checked=${useVault}
                onChange=${(event) => setUseVault(event.target.checked)} />Fetch an approved URL before each run</label>
              ${useVault && html`<div class="round-field">
                ${vaultError ? html`<small role="alert">${vaultError}</small>` : available === null ? html`<small>Opening Vault…</small>`
                  : html`
                    ${destination && !selected && html`<small class="round-error" role="alert">This destination is no longer approved.</small>`}
                    ${!team && !selected && html`<small>Turn off this request to save the Round. Skills can use linked secrets directly.</small>`}
                    ${team && available.length === 0 && html`<small>Approve a destination for this bot in Settings → Vault first.</small>`}
                    ${!team && selected && html`<${Destination} grant=${selected} />`}
                    ${team && available.map((grant) => html`<label class="round-consent" key=${grant.id}>
                      <input type="radio" name="destination" checked=${grant === selected} onChange=${() => setDestination(grant)} />
                      <${Destination} grant=${grant} />
                    </label>`)}
                    ${selected && html`<small>Before each run, the bot gets the response from this exact URL. Redirects are blocked.</small>`}
                  `}
                ${team && onVault && html`<button type="button" class="link" onClick=${onVault}>Manage destinations in Vault</button>`}
              </div>`}
            </div>`}
            <label class="round-field">T3 Code threads<span class="round-choice"><select value=${threads} onChange=${field(setThreads)}>
              ${Object.entries(threadAccess).map(([key, { name }]) => html`<option value=${key}>${name}</option>`)}
            </select><${Icon} name="down" size=${10} /></span></label>
            ${threads === "continue" && html`<small>Continues a thread once each time it stops, only with “Continue where you left off”. Name a model in the instructions to switch to it. Ask first rules still apply.${runner === "Claude Code" && " This round uses Claude too. To go on when Claude runs out, run bots with Codex or Antigravity."}</small>`}
          </div>
        </details>
        ${projectError && html`<small class="round-error" role="alert">${projectError}</small>`}
        ${maintenance && (!project || !access.allowSubagents || !folder) && html`<small role="status">For maintain-verification-skill, choose Project mode with Codex, set the starting folder and allow read-only subagents in Advanced settings.</small>`}
        ${!validFolder && html`<small class="round-error advanced-error" role="alert">Check the starting folder in Advanced settings.</small>`}
        ${useVault && vaultError && html`<small class="round-error advanced-error" role="alert">${vaultError}</small>`}
        ${useVault && available && !selected && html`<small class="round-error advanced-error" role="alert">${team ? "Select a Vault destination in Advanced settings." : "Turn off the unavailable request in Advanced settings."}</small>`}
        ${runner ? html`<div class="round-summary" id="round-summary">
          <div>Runs automatically with <strong>${runner}</strong> · ${computerName(mode)}${!access.computer && " (from bot)"}</div>
          <div>${project ? "Project" : "Bot"} mode · ${runner === "Codex" && "Codex runs in a read-only sandbox. "}Managed commands run ${runner === "Codex" && "outside that sandbox "}under the selected permissions.</div>
          ${webSearch && html`<strong class="round-risk">Live web search can send private details to external search providers.</strong>`}
          ${project && access.allowSubagents && html`<div>Read-only subagents are allowed.</div>`}
          ${mode === "fullAccess" && html`<strong class="round-risk">Commands can use linked secrets and change or delete files without asking.</strong>`}
          ${mode === "autoAcceptEdits" && html`<strong class="round-risk">File edits can run without approval.</strong>`}
          ${mode === "alwaysAllow" && html`<strong class="round-risk">A model can approve commands that change or delete files.</strong>`}
          ${access.publish && mode !== "neverAllow" && html`<strong class="round-risk">Publishing can run without approval.</strong>`}
          ${threads !== "none" && html`<div>Can ${threadAccess[threads].can}.</div>`}
          ${selected && useVault && html`<div>Fetches the approved URL using ${selected.name} before each run.</div>`}
          ${runIn === "thread" && html`<div>Runs in a persistent background thread.</div>`}
          ${folder && html`<div>Starts in ${folder}</div>`}
          ${access.skipApproval && html`<div>Stops if approval is needed.</div>`}
        </div>`
          : html`<p class="round-consent" role="status">
            ${agents ? "Choose Claude Code, Codex or Gemini (Antigravity) under “Run bots with” to run tasks locally." : unavailableBuild}
            ${agents && html`<button type="button" class="push" onClick=${onSettings}>Settings</button>`}
          </p>`}`}`}
      ${busy && html`<small role="status">Wait for this run to finish.</small>`}
      <div class="round-actions">
        ${round && !removing && html`<button type="button" class="remove-round" disabled=${busy} onClick=${() => setRemoving(true)}>Delete Round</button>`}
        <button type="button" class="push" onClick=${cancel}>Cancel</button>
        ${removing ? html`<button type="button" class="push danger" disabled=${busy} onClick=${remove}>Delete Round</button>`
          : html`<button type=${isTask ? "button" : "submit"} onClick=${isTask ? save : null} aria-describedby=${isTask && runner ? "round-summary" : null}
              class="push default" disabled=${!valid}>${round ? "Save Changes" : isTask ? "Schedule Round" : "Add Round"}</button>`}
      </div>
    </form>
  </${Dialog}>`;
}
