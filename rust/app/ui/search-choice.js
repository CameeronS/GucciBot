import "./vendor/ui-sdk.js";
import { html, useState } from "./preact.js";
import { Icon } from "./icons.js";

let nextId = 0;

/** Search option labels and details. Empty strings are valid choices (e.g. random voice). */
export function SearchChoice({ label, value, items, onChange, placeholder, disabled }) {
  const [id] = useState(() => `choice-${++nextId}`);
  const selected = items.find((item) => item.value === value);
  const shown = selected?.label ?? placeholder ?? value;
  const choose = ({ detail }) => {
    if (detail.reason === "item-press") onChange(detail.value);
  };
  const press = (event) => {
    if (event.isComposing) return;
    if (event.key === "Escape" || event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") event.currentTarget.closest("ui-combobox").open = false;
    }
  };
  const restoreFocus = (event) => {
    const root = event.currentTarget;
    if (!event.detail.value) queueMicrotask(() => {
      if (document.activeElement === document.body || root.contains(document.activeElement))
        root.querySelector("button")?.focus({ preventScroll: true });
    });
  };
  return html`<ui-combobox class="search-choice" default-value=${value} value=${value} auto-highlight="always"
    disabled=${disabled} onvaluechange=${choose} onopenchangecomplete=${restoreFocus}
    onopenchange=${(event) => { if (event.detail.value) event.currentTarget.query = ""; }}>
    <ui-combobox-trigger>
      <button class="choice" type="button" id=${id} aria-label=${label} title=${shown} disabled=${disabled}>
        <span class=${!selected && placeholder ? "choice-placeholder" : null}>${shown}</span>
        <i><${Icon} name="updown" size=${9.5} /></i>
      </button>
    </ui-combobox-trigger>
    <ui-combobox-content hidden anchor=${"#" + id} side-offset="5" onKeyDown=${press}>
      <label class="choice-search">
        <svg class="icon" aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" stroke-width="1.8">
          <circle cx="10" cy="10" r="7" /><path d="m15 15 6 6" />
        </svg>
        <ui-combobox-input>
          <input type="search" autofocus autocomplete="off" spellcheck="false" aria-label=${"Search " + label}
            placeholder="Search…" />
        </ui-combobox-input>
      </label>
      <ui-combobox-empty>No matches</ui-combobox-empty>
      <ui-combobox-list>
        ${items.map((item) => html`
          <ui-combobox-item key=${item.value} value=${item.value} label=${item.label} keywords=${item.detail}>
            <span>${item.label}</span>
            ${item.detail && html`<span class="choice-detail" title=${item.detail}>${item.detail}</span>`}
            <ui-combobox-item-indicator><${Icon} name="check" size=${13} /></ui-combobox-item-indicator>
          </ui-combobox-item>`)}
      </ui-combobox-list>
    </ui-combobox-content>
  </ui-combobox>`;
}
