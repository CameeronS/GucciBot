// Calling a bot by name with an @, such as "@Scout". core/src/tag.rs finds the same tags for the bots.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { Face } from "./face.js";

/** A name without case or accents. */
const plain = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** The user's words, with the bots they tagged set apart. */
export function Tagged({ text, bots }) {
  const names = bots.map((bot) => bot.name).sort((a, b) => b.length - a.length), parts = [];
  let from = 0;
  for (const { index } of text.matchAll(/(?<![\p{L}\p{N}_])@/gu)) {
    const said = text.slice(index + 1);
    const name = names.find((it) => plain(said.slice(0, it.length)) === plain(it) && !/^[\p{L}\p{N}]/u.test(said.slice(it.length)));
    if (!name) continue;
    const end = index + 1 + name.length;
    parts.push(text.slice(from, index), html`<b>${text.slice(index, end)}</b>`);
    from = end;
  }
  return [...parts, text.slice(from)];
}

/** The tag the caret is in, as where it starts and ends and what's typed of the name. */
function tagAt(text, caret) {
  const found = /(?:^|[\s([{])@([^@\n]*)$/.exec(text.slice(0, caret));
  return found && { from: caret - found[1].length - 1, to: caret, name: found[1] };
}

/** The bots whose name, or a word in it, starts with this. */
const fitting = (bots, name) => bots.filter((bot) => ` ${plain(bot.name)}`.includes(` ${plain(name)}`));

/** The menu of `bots` that opens while the user types an "@" in `field`. The field keeps the focus, so it has to pass
 * on `onInput`, and `onKeyDown`, which says whether the menu took the key. */
export function useTags({ field, bots, isOff, first }) {
  const [tag, setTag] = useState(() => first && tagAt(first, first.length)), [chosen, choose] = useState(0);
  const rows = tag && !isOff ? fitting(bots, tag.name) : [], at = Math.min(chosen, rows.length - 1);
  const close = () => setTag(null);
  const read = () => {
    const { value, selectionStart, selectionEnd } = field.current;
    return selectionStart === selectionEnd ? tagAt(value, selectionEnd) : null;
  };

  useEffect(() => void (isOff && close()), [isOff]);
  // Before the next event, which would still find the last tag otherwise.
  useLayoutEffect(() => {
    if (!tag) return;
    const move = () => {
      const now = read();
      if (now?.from === tag.from && now.to === tag.to) return;
      setTag(now && fitting(bots, now.name).length ? now : null);
    };
    document.addEventListener("selectionchange", move);
    return () => document.removeEventListener("selectionchange", move);
  }, [tag, bots]);

  const onInput = (event) => {
    const now = read(), isNew = now?.name === "" && event.inputType?.startsWith("insert");
    if (!tag && !isNew) return;
    setTag(now);
    choose(0);
  };
  const insert = (bot) => {
    const input = field.current, next = input.value[tag.to] ?? "";
    input.focus();
    // Takes a space that's there already along, so the caret ends up after it.
    input.setSelectionRange(tag.from, tag.to + (next === " " ? 1 : 0));
    // Typed in, so Undo takes it back.
    document.execCommand("insertText", false, `@${bot.name}${next === "\n" ? "" : " "}`);
    // Last, since "@Scout " could still become "@Scout Two".
    close();
  };
  const onKeyDown = (event) => {
    const { key, shiftKey, metaKey, ctrlKey, altKey } = event;
    if (!rows.length || shiftKey || metaKey || ctrlKey || altKey || event.isComposing || event.keyCode === 229) return false;
    const step = { ArrowDown: 1, ArrowUp: -1 }[key];
    if (step) choose((at + step + rows.length) % rows.length);
    else if (key === "Enter" || key === "Tab") insert(rows[at]);
    else if (key === "Escape") close();
    else return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  };

  const isOpen = rows.length > 0;
  return {
    onInput, onKeyDown,
    field: { "aria-autocomplete": "list", "aria-controls": isOpen ? "tags" : null, "aria-activedescendant": isOpen ? `tag-${rows[at].id}` : null, onBlur: close },
    menu: isOpen && html`<${TagMenu} rows=${rows} at=${at} onSelect=${choose} onInsert=${insert} />`,
  };
}

function TagMenu({ rows, at, onSelect, onInsert }) {
  const place = useRef();
  // Rows that only scroll past a resting pointer aren't chosen by it.
  const hover = (event, i) => i !== at && (event.movementX || event.movementY) && onSelect(i);
  // It opens upwards, over the conversation, and scrolls when there's little room.
  useLayoutEffect(() => {
    const fit = () => {
      const room = place.current.parentElement.getBoundingClientRect().top - place.current.closest("main").getBoundingClientRect().top;
      place.current.style.setProperty("--room", `${room}px`);
    };
    fit();
    addEventListener("resize", fit);
    return () => removeEventListener("resize", fit);
  });
  useLayoutEffect(() => place.current.children[at].scrollIntoView({ block: "nearest" }), [at, rows.length]);
  return html`<div class="tags" id="tags" role="listbox" aria-label="Bots" ref=${place}>
    ${rows.map((bot, i) => html`<button key=${bot.id} id=${`tag-${bot.id}`} type="button" role="option" tabindex="-1" aria-selected=${i === at}
        onPointerMove=${(event) => hover(event, i)} onClick=${() => onInsert(bot)}>
      <${Face} bot=${bot} size=${20} still /><span>${bot.name}</span>${bot.job && html`<small>${bot.job}</small>`}
    </button>`)}
  </div>`;
}
