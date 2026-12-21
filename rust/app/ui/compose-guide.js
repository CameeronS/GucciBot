import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { roundSkills } from "./app.js";
import { Choice, Dialog, Glide, Round, taskRunners } from "./parts.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { SearchChoice } from "./search-choice.js";
import { rememberSuggestion } from "./suggestions.js";

const days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

function weeklyRequest(day, skill, project) {
  const name = /\s|[,.!?]$/.test(project) ? `"${project}"` : project;
  return `Every ${day}, run /${skill}${project ? ` on @${name}` : ""}`;
}

export function ComposeGuide({ view, bot, field, text }) {
  const [open, setOpen] = useState(false);
  return html`<${Round} icon="compose" kind="guide-button" label="Compose guide" aria-haspopup="dialog"
    help="Compose guide · Mention a bot, use a skill or plan a weekly round" onClick=${() => setOpen(true)} />
    ${open && html`<${Guide} view=${view} bot=${bot} field=${field} text=${text} close=${() => setOpen(false)} />`}`;
}

function Guide({ view, bot, field, text, close }) {
  const runner = taskRunners[view.agents?.runner];
  const bots = view.bots.filter((it) => it.id !== bot.id)
    .map((bot) => ({ value: bot.id, label: `@${bot.name}`, detail: bot.job, bot }));
  const [mode, setMode] = useState(bots.length ? "Mention" : "Skill");
  const [skill, setSkill] = useState("");
  const [day, setDay] = useState(days[0]), [project, setProject] = useState("");
  const [skills, setSkills] = useState(null), [failed, setFailed] = useState(false);
  const mention = mode === "Mention", weekly = mode === "Weekly";
  const available = !bot.away;
  useEffect(() => {
    if (!available) return;
    let active = true;
    roundSkills().then((rows) => {
      if (active) setSkills(rows.map(({ name, description }) => ({ value: name, label: `/${name}`, detail: description })));
    }, () => active && setFailed(true));
    return () => { active = false; };
  }, [available]);

  // WeeklySkill::project accepts one @ and has no escape for a literal double quote.
  const projects = (view.localProjects ?? []).filter((name) => name && !/[@"\r\n]/.test(name))
    .map((name) => ({ value: name, label: name }));
  const problem = mention ? (!bots.length && "Add another bot to mention it here.")
    : bot.away ? "Use skills on the bot’s home computer."
    : weekly && !runner ? "Choose a task runner in Settings to schedule a skill."
    : weekly && (text.trim() || view.draft.images.length || view.draft.isImporting) ? "Start with an empty message to draft a weekly request."
    : failed ? "Couldn’t load skills. Reopen the guide to retry."
    : !skills ? "Loading skills…"
    : !skills.length ? "Open Skills in Bot Profile to enable a skill."
    : null;
  const selected = skills?.some((item) => item.value === skill);
  const missing = weekly && project && !projects.some((item) => item.value === project);
  const preview = weekly && !problem && selected && !missing && weeklyRequest(day, skill, project);
  const insert = (event, snippet) => {
    const input = field.current;
    if (!snippet || !input || input.readOnly || input.value !== text) return;
    const leading = !mention && !weekly && /^\s*\/[\w-]*(?=\s|$)/.exec(text);
    const at = mention ? input.selectionEnd : 0;
    const end = leading ? leading[0].length : at;
    const gap = at && !/\s/.test(text[at - 1]) ? " " : "";
    event.currentTarget.closest("dialog").close();
    close();
    input.focus();
    input.setSelectionRange(at, end);
    if (document.execCommand("insertText", false, gap + snippet + (weekly || /\s/.test(text[end] ?? "") ? "" : " "))) {
      rememberSuggestion(bot.id, mention ? "bot" : "skill", weekly ? skill : event.detail.value);
      if (weekly && project) rememberSuggestion(bot.id, "project", project);
    }
  };

  const dismissSearch = (event) => {
    if (weekly || event.key !== "Escape" || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    event.currentTarget.close();
    close();
    field.current?.focus();
  };
  return html`<${Dialog} class="sheet compose-guide" label="Compose guide" onClose=${close} onKeyDownCapture=${dismissSearch}
      onKeyDown=${(event) => event.stopPropagation()} onPointerDown=${(event) => event.target === event.currentTarget && close()}>
    <div class="guide-head">
      <div class="guide-modes" role="group" aria-label="Insert into draft">
        ${[["Mention", "robot"], ["Skill", "cube"], ["Weekly", "rounds"]].map(([item, icon]) => html`
          <button aria-pressed=${mode === item} onClick=${() => setMode(item)}>
            <${Icon} name=${icon} size=${12} />${item}
          </button>`)}
      </div>
      <button class="tool" aria-label="Close compose guide" onClick=${close}><${Icon} name="cross" size=${12} /></button>
      <${Glide} to='.guide-modes [aria-pressed="true"]' />
    </div>
    ${problem ? html`<p class="guide-message" role="status">${problem}</p>`
      : !weekly ? html`<${Suggestions} key=${mode} bots=${mention} items=${mention ? bots : skills} insert=${insert} />`
      : html`<div class="guide-week">
        <div class="row"><span>Skill</span><${SearchChoice} label="Skill" value=${skill} items=${skills} onChange=${setSkill} placeholder="Choose a skill" /></div>
        <${Choice} label="Every" value=${day} shown=${day} onChange=${setDay}>
          ${days.map((name) => html`<option value=${name}>${name}</option>`)}
        </${Choice}>
        <div class="row"><span>Project</span>
          <${SearchChoice} label="Project" value=${project} items=${[{ value: "", label: projects.length ? "No project" : "No local projects" }, ...projects]}
            onChange=${setProject} placeholder="No project" disabled=${!projects.length && !project} />
        </div>
        ${missing && html`<p role="status">Project unavailable. Choose another project or No project.</p>`}
        ${preview && html`<output>${preview}</output>`}
        <div class="guide-actions">
          <p>9 AM local time · Requires confirmation</p>
          <button class="push large default" disabled=${!preview} onClick=${(event) => insert(event, preview)}>Insert draft</button>
        </div>
      </div>`}
  </${Dialog}>`;
}

function Suggestions({ bots, items, insert }) {
  const input = useRef();
  useLayoutEffect(() => input.current.focus({ preventScroll: true }), []);
  const choose = (event) => {
    const item = items.find((item) => item.value === event.detail.value);
    if (item) insert(event, item.label);
  };
  const hint = bots ? "Search bots" : "Search skills";
  return html`<ui-command onaction=${choose}>
    <div class="guide-query">
      <span aria-hidden="true">${bots ? "@" : "/"}</span>
      <ui-command-input><input ref=${input} autofocus aria-label=${hint} placeholder=${hint + "…"} autocomplete="off" spellcheck="false" /></ui-command-input>
    </div>
    <ui-command-empty><span>${bots ? "No matching bots" : "No matching skills"}</span></ui-command-empty>
    <ui-command-list aria-label=${bots ? "Bots" : "Skills"}>
      ${items.map(({ value, label, detail, bot }) => html`
        <ui-command-item key=${value} value=${value} label=${label} keywords=${detail}>
          ${bot ? html`<${Face} bot=${bot} size=${32} still />` : html`<span class="guide-cube"><${Icon} name="cube" size=${13} /></span>`}
          <span class="guide-label"><strong>${label}</strong>${detail && html`<small>${detail}</small>`}</span>
          <kbd aria-hidden="true">↵</kbd>
        </ui-command-item>`)}
    </ui-command-list>
    <div class="guide-keys" aria-hidden="true"><kbd>↑</kbd><kbd>↓</kbd><b>Move</b><kbd>↵</kbd><b>Insert</b><kbd>Esc</kbd><b>Close</b></div>
  </ui-command>`;
}
