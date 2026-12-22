import { html, useLayoutEffect, useRef, useState } from "./preact.js";

const recentKey = (bot, kind) => `compose.${bot}.${kind}`;

export function recentSuggestions(bot, kind) {
  try {
    const values = JSON.parse(localStorage.getItem(recentKey(bot, kind)));
    return Array.isArray(values) ? values : [];
  } catch {
    return [];
  }
}

export function rememberSuggestion(bot, kind, value) {
  const values = [value, ...recentSuggestions(bot, kind).filter((it) => it !== value)];
  try {
    localStorage.setItem(recentKey(bot, kind), JSON.stringify(values.slice(0, 3)));
  } catch {
    // Completions also work with storage disabled.
  }
}

// Keep recent choices in a single group, with no duplicates in their original sections.
export function groupSuggestions(rows, recent, order) {
  const rank = (row) => recent.includes(row.key) ? recent.indexOf(row.key) : recent.length + order.indexOf(row.group);
  rows.sort((a, b) => rank(a) - rank(b));
  return rows.map((row) => recent.includes(row.key) ? { ...row, group: "Recent" } : row);
}

export const fold = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

function highlight(text, query, fuzzy = false) {
  if (!query) return text;
  const value = fold(text), match = fold(query), start = value.indexOf(match);
  if (start >= 0) return [text.slice(0, start), html`<mark>${text.slice(start, start + match.length)}</mark>`, text.slice(start + match.length)];
  if (!fuzzy) return text;
  let at = 0;
  const parts = [];
  for (const letter of match) {
    const i = value.indexOf(letter, at);
    if (i < 0) return text;
    parts.push(text.slice(at, i), html`<mark>${text[i]}</mark>`);
    at = i + 1;
  }
  return [...parts, text.slice(at)];
}

// A textarea has no DOM range for its caret. Wrap the same text at the same width, including any chip indent.
function position(input, menu) {
  const box = input.getBoundingClientRect(), style = getComputedStyle(input);
  const copy = document.createElement("div"), marker = document.createElement("span");
  Object.assign(copy.style, {
    position: "fixed", visibility: "hidden", left: "0", top: "0", width: `${input.clientWidth}px`,
    boxSizing: "border-box", padding: style.padding, font: style.font, lineHeight: style.lineHeight,
    letterSpacing: style.letterSpacing, textIndent: style.textIndent, textRendering: style.textRendering,
    whiteSpace: "pre-wrap", overflowWrap: "break-word",
  });
  marker.textContent = input.value.slice(input.selectionEnd) || "\u200b";
  copy.append(input.value.slice(0, input.selectionEnd), marker);
  document.body.append(copy);
  const caret = marker.getClientRects()[0];
  copy.remove();
  const x = box.left + input.clientLeft + caret.left - input.scrollLeft;
  const y = Math.max(box.top, Math.min(box.bottom, box.top + input.clientTop + caret.top - input.scrollTop));
  const below = y + caret.height + 8;
  const up = y > innerHeight - below;
  const room = up ? y - 16 : innerHeight - below - 8;
  const bounds = input.closest("main")?.getBoundingClientRect();
  const left = Math.max(8, (bounds?.left ?? 0) + 8), right = Math.min(innerWidth, bounds?.right ?? innerWidth) - 8;
  const width = Math.min(390, right - left);
  Object.assign(menu.style, {
    width: `${width}px`, left: `${Math.max(left, Math.min(right - width, x - 12))}px`,
    top: up ? "auto" : `${below}px`, bottom: up ? `${innerHeight - y + 8}px` : "auto",
    maxHeight: `${Math.min(322, room)}px`, transformOrigin: up ? "24px 100%" : "24px 0",
  });
  menu.style.setProperty("--from", up ? "6px" : "-6px");
}

function Menu({ field, id, label, rows, at, query, choose, insert, message, hint }) {
  const place = useRef();
  useLayoutEffect(() => {
    const input = field.current, menu = place.current;
    const fit = () => position(input, menu);
    const scroll = (event) => {
      if (!menu.contains(event.target)) fit();
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(input);
    addEventListener("resize", fit);
    document.addEventListener("scroll", scroll, true);
    return () => {
      observer.disconnect();
      removeEventListener("resize", fit);
      document.removeEventListener("scroll", scroll, true);
    };
  }, [query]);
  useLayoutEffect(() => {
    const list = place.current.querySelector("[role=listbox]");
    const item = list.querySelector('[aria-selected="true"]');
    if (!at) list.scrollTop = 0;
    else if (item) {
      const top = item.offsetTop, end = top + item.offsetHeight;
      if (top < list.scrollTop) list.scrollTop = top;
      else if (end > list.scrollTop + list.clientHeight) list.scrollTop = end - list.clientHeight;
    }
  }, [at, rows.length]);
  return html`<div class="compose-suggestions" ref=${place} onMouseDown=${(event) => event.preventDefault()}>
    <div id=${id} role="listbox" aria-label=${label}>
      ${rows.length ? rows.map((row, i) => html`
        ${row.group && row.group !== rows[i - 1]?.group && html`<div role="presentation" class="suggestion-group">${row.group}</div>`}
        <button key=${row.key} id=${`${id}-${i}`} type="button" role="option" tabindex="-1" aria-selected=${at === i}
          title=${row.detail} onClick=${() => insert(row)}
          onPointerMove=${(event) => (event.movementX || event.movementY) && choose(row.key)}>
          ${row.icon}
          <span class="suggestion-text"><strong>${row.prefix}${highlight(row.name, query, id === "skills")}</strong>
            ${row.detail && html`<small>${highlight(row.detail, query)}</small>`}</span>
          ${row.status && html`<span class="suggestion-status">${row.status}</span>`}
        </button>`) : html`<div class="suggestion-empty" role="status">${message}</div>`}
    </div>
    ${rows.length > 0 && html`<div class="suggestion-hint"><span>${hint}</span><span class="keys" aria-hidden="true"><kbd>↑</kbd><kbd>↓</kbd><b>Move</b><kbd>Tab</kbd><b>Insert</b><kbd>Esc</kbd></span></div>`}
  </div>`;
}

export function useSuggestions({ field, id, open, rows, query, close, insert, loading, ...display }) {
  const [chosen, choose] = useState(null);
  const at = Math.max(0, rows.findIndex((row) => row.key === chosen));
  const selected = open ? rows[at]?.key : null;
  useLayoutEffect(() => choose(selected), [selected, chosen]);
  const onKeyDown = (event) => {
    const { key, shiftKey, metaKey, ctrlKey, altKey } = event;
    if (!open || shiftKey || metaKey || ctrlKey || altKey || event.isComposing || event.keyCode === 229) return false;
    const step = { ArrowDown: 1, ArrowUp: -1 }[key];
    if (key === "Escape") close();
    else if (rows.length && step) choose(rows[(at + step + rows.length) % rows.length].key);
    else if (key === "Enter" || key === "Tab") {
      if (rows.length) insert(rows[at]);
      else if (!loading) return false;
    } else return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  };
  return {
    onKeyDown, reset: () => choose(null),
    field: {
      "aria-autocomplete": "list", "aria-controls": open ? id : null,
      "aria-activedescendant": open && rows.length ? `${id}-${at}` : null, onBlur: close,
    },
    menu: open && html`<${Menu} ...${{ field, id, rows, query, at, choose, insert, ...display }} />`,
  };
}
