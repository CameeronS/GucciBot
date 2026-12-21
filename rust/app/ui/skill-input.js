import { html, useEffect, useLayoutEffect, useMemo, useRef, useState } from "./preact.js";
import { roundSkills } from "./app.js";
import { rankSkills } from "./skill-search.js";
import { useRoom } from "./tags.js";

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

function useSkillList(runner, lookup) {
  const [list, setList] = useState(loading);
  useLayoutEffect(() => {
    if (!lookup || !runner) {
      setList(loading);
      return;
    }
    let active = true, timer;
    const refresh = async () => {
      try {
        const skills = await roundSkills();
        if (active) setList({ runner, skills, message: skills.length ? null : "No skills enabled. Check Connect apps in Bot Profile." });
      } catch {
        if (active) setList({ runner, skills: [], message: `Couldn’t load skills for ${runner}.` });
      }
      if (active) timer = setTimeout(refresh, 1000);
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
export function useSkills({ field, runner, chat, taskSkill }) {
  const menu = useRef();
  const [command, setCommand] = useState(null), [chosen, choose] = useState(null);
  const draftCommand = runner && chat && leadingCommand(chat.text);
  const list = useSkillList(runner, command ? "menu" : draftCommand?.name || taskSkill ? "chip" : null);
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
  const rows = useMemo(() => query == null ? [] : rankSkills(list.skills, query), [list.skills, query]);
  const at = Math.max(0, rows.findIndex(({ skill }) => skill.name === chosen));
  const selected = rows[at]?.skill.name;
  useLayoutEffect(() => choose(selected), [selected, command]);
  const open = !!runner && !!command && !(recognized && command.query === name && rows.every(({ skill }) => skill.name === name));
  const close = () => setCommand(null);
  const read = () => {
    setCommand(runner ? commandAt(field.current) : null);
    choose(null);
  };
  useEffect(() => void (!runner && close()), [runner]);
  useRoom(menu);
  useLayoutEffect(() => {
    if (open && rows.length) menu.current.children[at].scrollIntoView({ block: "nearest" });
  }, [open, at, rows.length]);

  const insert = ({ name }) => {
    const input = field.current, { from, to } = command;
    const next = input.value[to];
    input.focus();
    input.setSelectionRange(from, to + (next === " " ? 1 : 0));
    // Like @ tags, insert as typing so Undo restores what the user wrote.
    document.execCommand("insertText", false, `/${name}${next && next !== " " ? "" : " "}`);
    close();
  };
  const onKeyDown = (event) => {
    const { key, shiftKey, metaKey, ctrlKey, altKey } = event;
    if (!open || shiftKey || metaKey || ctrlKey || altKey || event.isComposing || event.keyCode === 229) return false;
    const step = { ArrowDown: 1, ArrowUp: -1 }[key];
    if (key === "Escape") close();
    else if (rows.length && step) choose(rows[(at + step + rows.length) % rows.length].skill.name);
    else if (key === "Enter" || key === "Tab") {
      if (rows.length) insert(rows[at].skill);
      else if (list !== loading) return false;
    } else return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  };
  const move = ({ key }) => {
    if (["ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"].includes(key)
        || (!rows.length && (key === "ArrowUp" || key === "ArrowDown"))) read();
  };
  return {
    missing: taskSkill && list.runner === runner && !list.skills.some((skill) => skill.name === taskSkill)
      ? list.message ?? `/${taskSkill} isn’t enabled. Check Connect apps in Bot Profile.` : null,
    onInput: read, onKeyDown, close,
    skill: recognized && !editing && !chat.text.slice(0, draftCommand.from).includes("\n") ? draftCommand : null,
    field: {
      "aria-autocomplete": "list", "aria-controls": open ? "skills" : null, "aria-activedescendant": open && rows.length ? `skill-${at}` : null,
      onKeyUp: move, onClick: read, onBlur: close,
      onSelect: ({ target }) => target.selectionStart !== target.selectionEnd && close(),
    },
    menu: open && html`<div class="skill-menu" ref=${menu} id="skills" role="listbox" aria-label="Skills"
        onMouseDown=${(event) => event.preventDefault()}>
      ${rows.length ? rows.map(({ skill }, i) => html`<button key=${skill.name} title=${skill.description} type="button" role="option" tabindex="-1"
          id=${`skill-${i}`} aria-selected=${i === at} onClick=${() => insert(skill)}
          onPointerMove=${(event) => (event.movementX || event.movementY) && choose(skill.name)}>
        <strong>/${skill.name}</strong><span>${skill.description}</span>
      </button>`) : html`<div class="skill-empty" role="status">${list.message ?? "No matching skills."}</div>`}
    </div>`,
  };
}

export function SkillInput({ value, onChange, runner, project }) {
  const taskSkill = /^\s*(?:(?:run|use)\s+)?[/$](?:pstack:)?([\w-]+)(?=\s|$|[.,:;!?])/i.exec(value.replace(weeklyRun, ""))?.[1].toLowerCase();
  const field = useRef(), skills = useSkills({ field, runner, taskSkill });
  return html`<div class="skill-input">
    <textarea ref=${field} id="round-task" aria-label="Instructions" rows="3" required value=${value}
      placeholder="Type / for skills or describe a task…"
      onInput=${(event) => { onChange(event.target.value); skills.onInput(); }} onKeyDown=${skills.onKeyDown} ...${skills.field} />
    ${skills.menu}
  </div>
  ${skills.missing && html`<small class="round-error" role="status">${skills.missing} ${project && "Project skills are checked in the starting folder when you save."}</small>`}`;
}
