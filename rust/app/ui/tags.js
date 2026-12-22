// Calling a bot by name with an @, such as "@Scout". core/src/tag.rs finds the same tags for the bots.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { Face, faceColor } from "./face.js";
import { Icon } from "./icons.js";
import { groupSuggestions, recentSuggestions, rememberSuggestion, useSuggestions } from "./suggestions.js";

/** A name without case or accents. */
const plain = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** Where the user tagged a bot, as `{ from, to, bot }` with `from` at the "@", in the order they come up. The longest
 * name goes first, so "@Scout Two" is Scout Two and not Scout. */
export function findTags(text, bots) {
  const sorted = [...bots].sort((a, b) => b.name.length - a.name.length), tags = [];
  for (const { index } of text.matchAll(/(?<![\p{L}\p{N}_])@/gu)) {
    if (index < (tags.at(-1)?.to ?? 0)) continue;
    const said = text.slice(index + 1);
    const bot = sorted.find(({ name }) => plain(said.slice(0, name.length)) === plain(name) && !/^[\p{L}\p{N}]/u.test(said.slice(name.length)));
    if (bot) tags.push({ from: index, to: index + 1 + bot.name.length, bot });
  }
  return tags;
}

/** The user's words, with the bots they tagged in their colors. */
export function Tagged({ text, bots }) {
  const parts = [];
  let from = 0;
  for (const tag of findTags(text, bots)) {
    parts.push(text.slice(from, tag.from), html`<b class="tag" style=${{ "--tag": faceColor(tag.bot) }}>${text.slice(tag.from, tag.to)}</b>`);
    from = tag.to;
  }
  return [...parts, text.slice(from)];
}

/** The text of `field` drawn again over it, where tags and the other `skills` can have colors. The field's own text is
 * see-through. The `skill` it starts with has a wider chip. */
export function Mirror({ field, text, bots, skill, skills, readOnly, projectNames }) {
  const place = useRef(), chip = useRef();
  useLayoutEffect(() => {
    if (!skill) return;
    const input = field.current, label = chip.current, plain = document.createElement("span");
    plain.textContent = `/${skill.name}`;
    Object.assign(plain.style, { position: "absolute", visibility: "hidden", whiteSpace: "pre" });
    const align = () => {
      place.current.append(plain);
      input.style.textIndent = `${label.getBoundingClientRect().width - plain.getBoundingClientRect().width}px`;
      plain.remove();
    };
    align();
    const sizes = new ResizeObserver(align);
    sizes.observe(label);
    return () => {
      sizes.disconnect();
      input.style.textIndent = "";
    };
  }, [skill?.name]);
  const follow = () => void (place.current.scrollTop = field.current.scrollTop);
  useLayoutEffect(follow);
  // It scrolls along with the field, and again when the field grows or shrinks, which can move its scroll.
  useEffect(() => {
    const input = field.current, sizes = new ResizeObserver(follow);
    input.addEventListener("scroll", follow);
    sizes.observe(input);
    return () => {
      input.removeEventListener("scroll", follow);
      sizes.disconnect();
    };
  }, []);
  const remove = (from, to, name) => !readOnly && html`<button type="button" class="remove-token"
    aria-label=${"Remove " + name} title=${"Remove " + name} onMouseDown=${(event) => event.preventDefault()}
    onClick=${() => {
      const input = field.current;
      if (input.readOnly || input.value !== text) return;
      input.focus();
      input.setSelectionRange(from, to + (text[to] === " " ? 1 : 0));
      document.execCommand("delete");
    }}><${Icon} name="cross" size=${10} /></button>`;
  const parts = [];
  let start = skill?.to ?? 0;
  const plainText = (value) => html`<span aria-hidden="true">${value}</span>`;
  const tags = projectNames ? findTags(text, projectNames.map((name) => ({
    name: /\s/.test(name) ? `"${name}"` : name, project: true,
  }))) : findTags(text, bots);
  for (const { from, to, bot } of [...tags, ...skills].sort((a, b) => a.from - b.from)) {
    if (from < start) continue;
    const name = text.slice(from, to);
    parts.push(plainText(text.slice(start, from)), bot ? html`<span class="tag draft-token" style=${{ "--tag": bot.project ? "var(--accent)" : faceColor(bot) }}>
      ${plainText(name)}${remove(from, to, name)}
    </span>` : html`<span class="skill-token draft-token">
      ${remove(from, to, name)}${plainText(name)}
    </span>`);
    start = to;
  }
  // A final line break needs a trailing space for the mirror to match the textarea.
  parts.push(plainText(text.slice(start) + (text.endsWith("\n") ? " " : "")));
  const label = skill?.name.replace(/[-_]+/g, " ").replace(/\b\w/g, (letter) => letter.toUpperCase());
  return html`<div class="mirror" ref=${place}>${skill && plainText(text.slice(0, skill.from))}${skill && html`<span class="skill-chip" ref=${chip}>
    <${Icon} name="cube" size=${10} />${plainText(label)}${remove(skill.from, skill.to, "/" + skill.name)}
  </span>`}${parts}</div>`;
}

function tagAt(text, caret) {
  const found = /(?:^|[\s([{])@([^@\n]*)$/.exec(text.slice(0, caret));
  return found && { from: caret - found[1].length - 1, to: caret, name: found[1] };
}

const activity = { working: "Working", typing: "Typing", round: "Running Round", waiting: "Needs you", speaking: "Speaking" };

export function useTags({ field, bots, groups = [], botId, projects, isOff, first }) {
  const [tag, setTag] = useState(() => first && tagAt(first, first.length));
  const close = () => setTag(null);
  const read = () => {
    const { value, selectionStart, selectionEnd } = field.current;
    return selectionStart === selectionEnd ? tagAt(value, selectionEnd) : null;
  };
  useEffect(() => void (isOff && close()), [isOff]);
  useLayoutEffect(() => {
    if (!tag) return;
    const move = () => {
      const now = read();
      if (now?.from !== tag.from || now.to !== tag.to || now.name !== tag.name) setTag(now);
    };
    document.addEventListener("selectionchange", move);
    return () => document.removeEventListener("selectionchange", move);
  }, [tag]);

  const kind = projects ? "project" : "bot";
  const query = tag ? plain(tag.name.replace(/^"/, "")) : "";
  const matches = [];
  if (tag && !isOff) {
    for (const bot of bots) {
      const team = !projects && groups.find((it) => it.id === bot.group)?.name;
      const group = projects ? "Projects" : team || "Bots";
      const detail = [bot.tag, bot.job].filter(Boolean).join(" · ");
      if (![bot.name, detail, team].some((value) => value && plain(value).includes(query))) continue;
      matches.push({
        key: projects ? bot.name : bot.id, name: bot.name, group, detail, status: activity[bot.activity],
        icon: projects ? html`<${Icon} name="folder" size=${16} />` : html`<${Face} bot=${bot} size=${28} still />`,
      });
    }
  }
  const rows = matches.length ? groupSuggestions(matches, recentSuggestions(botId, kind), ["Projects", "Bots", ...groups.map((it) => it.name)]) : [];
  const insert = ({ key, name }) => {
    const input = field.current, next = input.value[tag.to] ?? "";
    input.focus();
    input.setSelectionRange(tag.from, tag.to + (next === " " ? 1 : 0));
    const mention = projects && /\s/.test(name) ? `"${name}"` : name;
    document.execCommand("insertText", false, `@${mention}${next === "\n" ? "" : " "}`);
    rememberSuggestion(botId, kind, key);
    close();
  };
  const suggestions = useSuggestions({
    field, id: "tags", label: projects ? "Projects" : "Bots", rows, query, insert, close,
    open: !!tag && !isOff && (rows.length > 0 || !/\s/.test(query)),
    hint: projects ? "Choose a local project" : "Search by name, role or team",
    message: bots.length ? `No matching ${kind}s.` : projects ? "No local projects available." : "No other bots to mention.",
  });
  const onInput = (event) => {
    const now = read();
    if (!tag && !event.inputType?.startsWith("insert")) return;
    if (!tag && now && !event.data?.includes("@") && now.name) return;
    setTag(now);
    suggestions.reset();
  };
  return { ...suggestions, onInput };
}
