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

// A command is a word of its own, so paths, links and dates never match. home/src/bot/skills.rs finds the same ones.
const closing = /[.,:;!?)"']/, wordEnd = `(?=${closing.source}*(?:\\s|$))`;
const commands = new RegExp(`(?<=^|\\s)/([\\w-]+)${wordEnd}`, "g"), restOfWord = new RegExp(`^[\\w-]*${wordEnd}`);

/** The command at the caret, as `{ from, caret, to, query }`. It `leads` with nothing but a weekly schedule before it, and
 * others only count `anywhere`. */
function commandAt({ value, selectionStart: caret, selectionEnd }, anywhere) {
  const typed = caret === selectionEnd && /(?<=^|\s)\/([\w-]*)$/.exec(value.slice(0, caret));
  const rest = typed && restOfWord.exec(value.slice(caret));
  if (!rest) return null;
  const from = typed.index, before = value.slice(0, from);
  const leads = !before.trim() || weeklyRun.exec(before)?.[0] === before;
  return leads || anywhere ? { from, caret, to: caret + rest[0].length, query: typed[1].toLowerCase(), leads } : null;
}

const loading = { skills: [], message: "Loading skills…" };

/** What the app does itself, in home/src/bot/answering.rs, also when a skill with this name is installed. A search only
 * finds it by its name, so it has no `description`. */
const notion = { name: "notion", description: "", detail: "Find and read pages, and change them once you approve." };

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
    refresh();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [runner, lookup]);
  return list.runner === runner ? list : loading;
}

/** The menu of skills that opens while the user types a "/" in `field`, unless there's no `runner`. A Round only runs the
 * skill it starts with, so elsewhere in the text it only opens in a `chat`. It works like `useTags`, and also needs a
 * `close` when the app changes the text. */
export function useSkills({ field, runner, chat, taskSkill, botId }) {
  const [command, setCommand] = useState(null);
  const named = runner && chat ? [...chat.text.matchAll(commands)] : [];
  const lookup = chat ? (command ? "menu" : named.length ? "chip" : null)
    : command || taskSkill ? "round" : "picker";
  const list = useSkillList(runner, lookup, !!chat);
  const isSkill = (name) => list.skills.some((skill) => skill.name === name.toLowerCase());
  // Only at the start of a message to a bot on this computer. It's there before Notion is connected, as the answer says how to.
  const takesNotion = (from) => !!chat?.local && !chat.text.slice(0, from).trim();
  const isCommand = (from, name) => isSkill(name) || (name === notion.name && takesNotion(from));
  const recognized = named.map(({ index, 1: name }) => ({ from: index, to: index + 1 + name.length, name }))
    .filter(({ from, name }) => isCommand(from, name));
  // Only one with nothing but spaces before it can have a chip that's wider than its text.
  const first = recognized[0] && /^[^\S\n]*$/.test(chat.text.slice(0, recognized[0].from)) ? recognized[0] : null;
  const [editing, setEditing] = useState(false);
  useLayoutEffect(() => {
    if (!first) return;
    const input = field.current;
    const move = () => setEditing(input.selectionStart < first.to && input.selectionEnd >= first.from);
    move();
    document.addEventListener("selectionchange", move);
    return () => document.removeEventListener("selectionchange", move);
  }, [first?.from, first?.to]);
  const skill = editing ? null : first;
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
  const offersNotion = !!command && list !== loading && takesNotion(command.from);
  const rows = useMemo(() => {
    if (query == null) return [];
    const sections = botId && botId === connections?.botId ? connections : null;
    const owned = new Set(sections?.owned.map((skill) => skill.name));
    const shared = new Set(sections?.private.map((skill) => skill.name));
    const matches = rankSkills(offersNotion ? [...list.skills.filter((skill) => skill.name !== notion.name), notion] : list.skills, query).map(({ skill }) => {
      const group = skill === notion ? "Plugins" : owned.has(skill.name) ? "Bot skills" : shared.has(skill.name) ? "Private skills" : "Skills";
      return {
        key: skill.name, name: skill.name, prefix: "/", detail: skill.detail ?? skill.description,
        group: query ? null : group, icon: html`<${Icon} name=${skill === notion ? "plug" : "cube"} size=${16} />`,
      };
    });
    return query ? matches : groupSuggestions(matches, recentSuggestions(botId, "skill"), ["Bot skills", "Private skills", "Skills", "Plugins"]);
  }, [list, query, botId, connections, offersNotion]);
  const weekly = !!chat && weeklyRun.exec(chat.text);
  const isDone = !!command && command.caret === command.to && recognized.some(({ from }) => from === command.from)
    && rows.every((row) => row.name === query);
  // Further on, a word like "/tmp" is likely just text.
  const open = !!runner && !!command && !isDone && (command.leads || !query || rows.length > 0 || list === loading);
  const close = () => setCommand(null);
  useEffect(() => void (!runner && close()), [runner]);
  const insert = ({ name }) => {
    const input = field.current, { from, caret, to } = command;
    // What follows a new "/" stays, but a skill that's there already is replaced.
    const end = isCommand(from, input.value.slice(from + 1, to)) ? to : caret, next = input.value[end] ?? "";
    input.focus();
    input.setSelectionRange(from, end + (next === " " ? 1 : 0));
    document.execCommand("insertText", false, `/${name}${next !== " " && (/\s/.test(next) || closing.test(next)) ? "" : " "}`);
    rememberSuggestion(botId, "skill", name);
    close();
  };
  const suggestions = useSuggestions({
    field, id: "skills", label: "Skills", rows, query, insert, open, close, loading: list === loading,
    message: list.message ?? "No matching skills.",
    hint: weekly ? "Next · on @project" : "Add instructions after the skill",
  });
  const [offer, setOffer] = useState(false);
  const read = (typed) => {
    const { value, selectionStart, selectionEnd } = field.current;
    const prefix = chat && weeklyRun.exec(value);
    setOffer(!!prefix && selectionStart === selectionEnd && selectionEnd === value.length && /^\/[\w-]+\s+$/i.test(value.slice(prefix[0].length)));
    const now = runner ? commandAt(field.current, !!chat) : null;
    // Pasting, erasing or typing on after Escape opens nothing in the middle of a text. WebKit ends a composition by
    // erasing it and then putting it in at once.
    const isNew = now?.from !== command?.from && !now?.leads;
    setCommand(typed && isNew && !/^history/.test(typed.inputType)
      && !(/^insert((Composition)?Text|FromComposition)$/.test(typed.inputType) && typed.data?.includes("/")) ? null : now);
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
        || (!(open && rows.length) && (key === "ArrowUp" || key === "ArrowDown"))) read();
  };
  return {
    list,
    missing: taskSkill && list.runner === runner && !list.skills.some((skill) => skill.name === taskSkill)
      ? list.message ?? `/${taskSkill} isn’t enabled. Open Skills in Bot Profile.` : null,
    onInput: read, onKeyDown, close: () => { close(); setOffer(false); },
    skill, inline: recognized.filter((it) => it !== skill),
    field: {
      ...suggestions.field, onKeyUp: move, onClick: () => read(),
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
      onInput=${(event) => { onChange(event.target.value); skills.onInput(event); }} onKeyDown=${skills.onKeyDown} ...${skills.field} />
    ${skills.menu}
  </div>
  ${skills.missing && html`<small class="round-error" role="status">${skills.missing} ${project && "Project skills are checked in the starting folder when you save."}</small>`}`;
}
