import { html, useEffect, useLayoutEffect, useMemo, useRef, useState } from "./preact.js";
import { roundSkills, skillConnections } from "./app.js";
import { rankSkills } from "./skill-search.js";
import { SearchChoice } from "./search-choice.js";
import { Icon } from "./icons.js";
import { groupSuggestions, recentSuggestions, rememberSuggestion, useSuggestions } from "./suggestions.js";

const weeklyRun = /^\s*every\s+(?:Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday),?\s+run\s+/i;

export function projectMention(text) {
  const prefix = weeklyRun.exec(text);
  return !!prefix && /^\/[\w-]+\s+on\s+@[^@\n]*$/i.test(text.slice(prefix[0].length));
}

function leadingCommand(value) {
  const found = /^\s*\/[\w-]*(?=\s|$)/.exec(value);
  if (!found) return null;
  const from = found[0].indexOf("/"), to = found[0].length;
  return { from, to, name: value.slice(from + 1, to) };
}

function commandAt({ value, selectionStart, selectionEnd }) {
  const offset = weeklyRun.exec(value)?.[0].length ?? 0;
  const command = leadingCommand(value.slice(offset));
  if (!command || selectionStart !== selectionEnd) return null;
  const from = command.from + offset, to = command.to + offset;
  if (selectionStart <= from || selectionStart > to) return null;
  return { from, to, query: value.slice(from + 1, selectionStart).toLowerCase() };
}

const loading = { skills: [], message: "Loading skills…" };

function useSkillList(runner, lookup, isChat) {
  const [list, setList] = useState(loading);
  useLayoutEffect(() => {
    if (!lookup || !runner) {
      setList(loading);
      return;
    }
    let active = true, timer;
    const refresh = async () => {
      try {
        const skills = await roundSkills(isChat ? null : runner);
        if (active) setList({ runner, skills, message: skills.length ? null : "No skills enabled. Open Skills in Bot Profile." });
      } catch {
        if (active) setList({ runner, skills: [], message: `Couldn’t load skills for ${runner}.` });
      }
      if (active && lookup !== "picker") timer = setTimeout(refresh, 1000);
    };
    if (lookup === "menu") setList(loading);
    refresh();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [runner, lookup]);
  return list.runner === runner ? list : loading;
}

/** The menu of skills that opens while the user types a "/" at the start of `field`, unless there's no `runner`. It
 * works like `useTags`, and also needs a `close` when the app changes the text. */
export function useSkills({ field, runner, chat, taskSkill, botId }) {
  const [command, setCommand] = useState(null);
  const draftCommand = runner && chat && leadingCommand(chat.text);
  const lookup = chat ? (command ? "menu" : draftCommand?.name ? "chip" : null)
    : command || taskSkill ? "round" : "picker";
  const list = useSkillList(runner, lookup, !!chat);
  const name = draftCommand?.name.toLowerCase();
  const recognized = draftCommand && ((chat.local && draftCommand.name === "notion") || list.skills.some((skill) => skill.name === name));
  const [editing, setEditing] = useState(false);
  useLayoutEffect(() => {
    if (!recognized) return;
    const input = field.current;
    const move = () => setEditing(input.selectionStart < draftCommand.to && input.selectionEnd >= draftCommand.from);
    move();
    document.addEventListener("selectionchange", move);
    return () => document.removeEventListener("selectionchange", move);
  }, [recognized, draftCommand?.from, draftCommand?.to]);
  const query = command?.query;
  // Connections only label sections. A slow or failed lookup must not delay completion.
  const [connections, setConnections] = useState(null);
  useEffect(() => {
    if (!botId || query !== "" || list === loading) return;
    let active = true;
    skillConnections(botId).then((value) => {
      if (active) setConnections({ botId, ...value });
    }).catch(() => { if (active) setConnections(null); });
    return () => { active = false; };
  }, [botId, list, query]);
  const rows = useMemo(() => {
    if (query == null) return [];
    const sections = botId && botId === connections?.botId ? connections : null;
    const owned = new Set(sections?.owned.map((skill) => skill.name));
    const shared = new Set(sections?.private.map((skill) => skill.name));
    const matches = rankSkills(list.skills, query).map(({ skill }) => {
      const group = owned.has(skill.name) ? "Bot skills" : shared.has(skill.name) ? "Private skills" : "Skills";
      return {
        key: skill.name, name: skill.name, prefix: "/", detail: skill.description,
        group: query ? null : group, icon: html`<${Icon} name="cube" size=${16} />`,
      };
    });
    return query ? matches : groupSuggestions(matches, recentSuggestions(botId, "skill"), ["Bot skills", "Private skills", "Skills"]);
  }, [list, query, botId, connections]);
  const weekly = !!chat && weeklyRun.exec(chat.text);
  const open = !!runner && !!command && !(recognized && command.query === name && rows.every((row) => row.name === name));
  const close = () => setCommand(null);
  useEffect(() => void (!runner && close()), [runner]);
  const insert = ({ name }) => {
    const input = field.current, { from, to } = command;
    const next = input.value[to];
    input.focus();
    input.setSelectionRange(from, to + (next === " " ? 1 : 0));
    document.execCommand("insertText", false, `/${name}${next && next !== " " ? "" : " "}`);
    rememberSuggestion(botId, "skill", name);
    close();
  };
  const suggestions = useSuggestions({
    field, id: "skills", label: "Skills", rows, query, insert, open, close, loading: list === loading,
    message: list.message ?? "No matching skills.",
    hint: weekly ? "Next · on @project" : "Add instructions after the skill",
  });
  const [offer, setOffer] = useState(false);
  const read = () => {
    const { value, selectionStart, selectionEnd } = field.current;
    const prefix = chat && weeklyRun.exec(value);
    setOffer(!!prefix && selectionStart === selectionEnd && selectionEnd === value.length && /^\/[\w-]+\s+$/i.test(value.slice(prefix[0].length)));
    setCommand(runner ? commandAt(field.current) : null);
    suggestions.reset();
  };
  const nextProject = !!runner && offer && weekly && /^\/[\w-]+\s+$/.test(chat.text.slice(weekly[0].length));
  const addProject = () => {
    document.execCommand("insertText", false, "on @");
    setOffer(false);
  };
  const onKeyDown = (event) => {
    if (nextProject && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey && !event.isComposing && event.keyCode !== 229
        && (event.key === "Escape" || event.key === "Tab")) {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Tab") addProject();
      else setOffer(false);
      return true;
    }
    return suggestions.onKeyDown(event);
  };
  const move = ({ key }) => {
    if (["ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"].includes(key)
        || (!rows.length && (key === "ArrowUp" || key === "ArrowDown"))) read();
  };
  return {
    list,
    missing: taskSkill && list.runner === runner && !list.skills.some((skill) => skill.name === taskSkill)
      ? list.message ?? `/${taskSkill} isn’t enabled. Open Skills in Bot Profile.` : null,
    onInput: read, onKeyDown, close: () => { close(); setOffer(false); },
    skill: recognized && !editing && !chat.text.slice(0, draftCommand.from).includes("\n") ? draftCommand : null,
    field: {
      ...suggestions.field, onKeyUp: move, onClick: read,
      onSelect: ({ target }) => {
        if (target.selectionStart !== target.selectionEnd) close();
        if (target.selectionStart !== target.value.length) setOffer(false);
      },
    },
    menu: suggestions.menu || (nextProject && html`<button type="button" class="suggestion-next" tabindex="-1"
      onMouseDown=${(event) => event.preventDefault()} onClick=${addProject}>
      <${Icon} name="folder" size=${13} />Add a project · on @<kbd>Tab</kbd>
    </button>`),
  };
}

export function SkillInput({ value, onChange, runner, project }) {
  const weekly = weeklyRun.exec(value)?.[0] ?? "";
  const task = value.slice(weekly.length);
  const command = /^(\s*(?:(?:run|use)\s+)?)[/$](?:pstack:)?([\w-]*)(?=\s|$|[.,:;!?])/i.exec(task);
  const taskSkill = command?.[2].toLowerCase();
  const field = useRef(), skills = useSkills({ field, runner, taskSkill });
  const items = skills.list.skills.map(({ name, description }) => ({ value: name, label: `/${name}`, detail: description }));
  const pick = (name) => {
    const prefix = weekly + (command?.[1] ?? "");
    const rest = command ? task.slice(command[0].length) : task;
    skills.close();
    onChange(`${prefix}/${name}${command && rest ? "" : " "}${rest}`);
  };
  return html`
  <${SearchChoice} label="Skill" value=${taskSkill ?? ""} items=${items} onChange=${pick}
    placeholder=${runner ? skills.list.message ?? "Search skills" : "Choose a runner to use skills"} disabled=${!items.length} />
  <div class="skill-input">
    <textarea ref=${field} id="round-task" aria-label="Instructions" rows="3" required value=${value}
      placeholder="Type / for skills or describe a task…"
      onInput=${(event) => { onChange(event.target.value); skills.onInput(); }} onKeyDown=${skills.onKeyDown} ...${skills.field} />
    ${skills.menu}
  </div>
  ${skills.missing && html`<small class="round-error" role="status">${skills.missing} ${project && "Project skills are checked in the starting folder when you save."}</small>`}`;
}
