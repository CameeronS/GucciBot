import "./vendor/ui-sdk.js";
import { html } from "./preact.js";
import { Dialog, isMac } from "./parts.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";

const Search = () => html`<svg class="icon" aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" stroke-width="1.8">
  <circle cx="10" cy="10" r="7" /><path d="m15 15 6 6" />
</svg>`;

export const PaletteButton = ({ onClick }) => html`
  <button class="tool palette-button" aria-label="Command palette" aria-haspopup="dialog"
    title=${`Command palette (${isMac ? "⌘" : "Ctrl+"}K)`} onClick=${onClick}><${Search} /></button>`;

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
          ${bot ? html`<${Face} bot=${bot} size=${22} still />` : html`<${Icon} name=${icon} size=${16} />`}
          <strong>${label}</strong>
          ${hint && html`<small>${hint}</small>`}
        </ui-command-item>`)}
    </ui-command-group>`;
  return html`<${Dialog} class="sheet palette" label="Command palette" onClose=${onClose} onKeyDownCapture=${press}
      onPointerDown=${(event) => event.target === event.currentTarget && onClose()}>
    <ui-command onaction=${choose}>
      <div class="palette-search">
        <${Search} />
        <ui-command-input><input autofocus aria-label="Search commands" placeholder="Search commands or bots…" autocomplete="off" spellcheck="false" /></ui-command-input>
        <kbd>Esc</kbd>
      </div>
      <ui-command-empty><span>No commands found</span></ui-command-empty>
      <ui-command-list aria-label="Commands">
        ${group("Actions", commands.filter((it) => !it.bot))}
        ${group("Switch bot", commands.filter((it) => it.bot))}
      </ui-command-list>
      <div class="palette-keys" aria-hidden="true"><kbd>↑</kbd><kbd>↓</kbd> Navigate <kbd>↵</kbd> Run</div>
    </ui-command>
  </${Dialog}>`;
}
