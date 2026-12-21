import "./vendor/ui-sdk.js";
import { html } from "./preact.js";
import { Dialog, HotkeyLabel, isMac } from "./parts.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";

/** As a search field in the sidebar, or as an icon where there's no sidebar. */
export const PaletteButton = ({ wide, onClick }) => html`
  <button class=${wide ? "finder" : "tool palette-button"} aria-label="Command palette" aria-haspopup="dialog"
    title=${`Command palette (${isMac ? "⌘" : "Ctrl+"}K)`} onClick=${onClick}>
    <${Icon} name="search" size=${wide ? 12 : 14} />${wide && html`<span>Search</span><kbd>${isMac ? "⌘K" : "Ctrl K"}</kbd>`}
  </button>`;

/** The keys of a hint that is a shortcut, such as ⇧⌘N or Ctrl+Shift+N. */
const keysOf = (hint) => /^(Ctrl\+(Shift\+)?|[⇧⌃⌥⌘]+).$/.test(hint) && (hint.startsWith("Ctrl") ? hint.split("+") : [...hint]);

export function Palette({ commands, onClose }) {
  const choose = (event) => {
    const command = commands.find((it) => it.id === event.detail.value);
    if (!command) return;
    onClose();
    command.run();
  };
  // Escape dismisses the whole palette, including a search, without cancelling a recording behind it.
  const press = (event) => {
    if (event.key !== "Escape" || event.isComposing) return;
    event.stopPropagation();
    event.preventDefault();
    onClose();
  };
  const group = (name, items) => items.length > 0 && html`
    <ui-command-group>
      <ui-command-group-label>${name}</ui-command-group-label>
      ${items.map(({ id, label, icon, bot, keywords, hint }) => html`
        <ui-command-item key=${id} value=${id} label=${label} keywords=${keywords}>
          <span class="command-tile">${bot ? html`<${Face} bot=${bot} size=${26} still />` : html`<${Icon} name=${icon} size=${13} />`}</span>
          <strong>${label}</strong>
          ${keysOf(hint) ? html`<${HotkeyLabel} keys=${keysOf(hint)} />` : hint && html`<small>${hint}</small>`}
        </ui-command-item>`)}
    </ui-command-group>`;
  return html`<${Dialog} class="sheet palette" label="Command palette" onClose=${onClose} onKeyDownCapture=${press}
      onPointerDown=${(event) => event.target === event.currentTarget && onClose()}>
    <ui-command onaction=${choose}>
      <div class="palette-search">
        <${Icon} name="search" size=${15} />
        <ui-command-input><input autofocus aria-label="Search commands" placeholder="Search commands or bots…" autocomplete="off" spellcheck="false" /></ui-command-input>
        <kbd>Esc</kbd>
      </div>
      <ui-command-empty><span><${Icon} name="search" size=${18} />No commands found</span></ui-command-empty>
      <ui-command-list aria-label="Commands">
        ${group("Actions", commands.filter((it) => !it.bot))}
        ${group("Switch bot", commands.filter((it) => it.bot))}
      </ui-command-list>
      <div class="palette-keys" aria-hidden="true"><kbd>↑</kbd><kbd>↓</kbd><span>Navigate</span><kbd>↵</kbd><span>Run</span></div>
    </ui-command>
  </${Dialog}>`;
}
