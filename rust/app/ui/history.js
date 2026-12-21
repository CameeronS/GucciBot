import { html, useState } from "./preact.js";
import { act } from "./app.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { Choice, Dialog } from "./parts.js";

export function ChatHistory({ bot, view }) {
  const [by, setBy] = useState(null), [deleting, setDeleting] = useState(null);
  const close = () => setBy(null);
  const busy = !view.isUsable || view.phase.is !== "ready" || view.isHandsFree;
  const hasChat = !!bot.thread && view.lines.length > 0;
  const current = { thread: bot.thread, title: "Current chat" };
  const chats = [...(hasChat ? [current] : []), ...(bot.archivedChats ?? [])];
  return html`
    <button class="tool" aria-label="Chat History" aria-haspopup="dialog" title="Chat History"
      onClick=${(event) => setBy(event.currentTarget)}><${Icon} name="history" size=${14} /></button>
    ${by && html`<${Dialog} by=${by} label="Chat History" onClose=${close}>
      <div class="history">
        <h4>${bot.name}</h4>
        <button disabled=${busy || !hasChat} aria-label="New Chat"
          onClick=${() => { close(); act("newChat", { bot: bot.id, thread: bot.thread }); }}>
          <${Icon} name="compose" size=${13} />
          <span>New Chat<small>Start fresh. Ask about a previous chat to look it up.</small></span>
        </button>
        <label>
          <${Icon} name="threads" size=${13} />
          <span>Agent Starts New Chats<small>When a chat gets long, save notes and start a new one.</small></span>
          <input type="checkbox" role="switch" aria-label="Agent Starts New Chats" checked=${!!bot.autoChats}
            disabled=${!view.isUsable} onChange=${(event) => act("autoChats", { bot: bot.id, on: event.target.checked })} />
        </label>
        <button class="danger" disabled=${busy || !chats.length} onClick=${() => { close(); setDeleting(chats); }}>
          <${Icon} name="trash" size=${13} />Delete History
        </button>
      </div>
    </${Dialog}>`}
    ${deleting && html`<${DeleteHistory} bot=${bot} chats=${deleting} busy=${busy} onClose=${() => setDeleting(null)} />`}`;
}

function DeleteHistory({ bot, chats, busy, onClose }) {
  const [selected, select] = useState(chats[0]);
  const remove = () => {
    onClose();
    act("deleteHistory", { bot: bot.id, thread: selected.thread, archived: selected.thread !== bot.thread });
  };
  return html`<${Dialog} label="Delete History" role="alertdialog" onClose=${onClose}>
    <div class="alert delete-history">
      <${Face} bot=${bot} size=${60} still />
      <h4>Delete chat history for ${bot.name}?</h4>
      ${chats.length > 1 && html`<${Choice} label="Chat" shown=${selected.title} value=${selected.thread}
        onChange=${(id) => select(chats.find((chat) => chat.thread === id))}>
        ${chats.map((chat) => html`<option value=${chat.thread}>${chat.title}</option>`)}
      </${Choice}>`}
      <p>GucciBot will permanently delete the messages and notes for “${selected.title}”. Other chats and bot settings stay intact.
        Providers may keep their own copies.</p>
      <button class="push large danger" disabled=${busy} onClick=${remove}>Delete History</button>
      <button class="push large" autofocus onClick=${onClose}>Cancel</button>
    </div>
  </${Dialog}>`;
}
