// Where the user writes a message.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, onDropping, openWindow, pasteImage, pickImages } from "./app.js";
import { Icon } from "./icons.js";
import { Images } from "./images.js";
import { Dialog, DictationControls, grow, isMac, Middle, Notice, onArrows, Round, Spinner, useEscape } from "./parts.js";

/** Six lines, as many as fit in 112. */
const most = 108;

export function Composer({ view, bot, canAttach }) {
  const { draft, contact } = view, field = useRef();
  const [text, setText] = useState(draft.text), [isDropping, setDropping] = useState(false);
  const needsConnection = draft.images.length > 0 && !view.isConnected;
  const isRemote = draft.images.length > 0 && contact?.thread.environment != null;
  const isEmpty = !draft.images.length && !text.trim();
  const isDictating = draft.dictation != null;
  const canSend = !isEmpty && !draft.isSending && !draft.isImporting && !isDictating && view.canSubmit && !needsConnection && !isRemote;
  const space = isDictating && draft.dictation && text && !/\s$/.test(text) ? " " : "";
  const shown = isDictating ? text + space + draft.dictation : text;

  // The user's own typing is in the field already, so only what the app changed goes in.
  const taken = useRef({ revision: draft.revision, wasDictating: isDictating });
  useLayoutEffect(() => {
    const { revision, wasDictating } = taken.current, input = field.current;
    taken.current = { revision: draft.revision, wasDictating: isDictating };
    const isNew = revision !== draft.revision;
    if (isNew) setText(draft.text);
    if (!wasDictating || isDictating) return;
    input.focus();
    if (!isNew || !draft.text.startsWith(text)) return;
    // Typed in at once, so Undo removes the dictation in one step.
    input.value = text;
    input.setSelectionRange(text.length, text.length);
    if (draft.text !== text) document.execCommand("insertText", false, draft.text.slice(text.length));
  }, [draft.revision, isDictating]);

  useLayoutEffect(() => {
    grow(field.current, most);
    if (isDictating) field.current.scrollTop = field.current.scrollHeight;
  }, [shown]);
  useEffect(() => {
    field.current.focus({ preventScroll: true });
    const stop = onDropping(setDropping);
    const resize = () => grow(field.current, most);
    addEventListener("resize", resize);
    return () => {
      removeEventListener("resize", resize);
      stop?.then((it) => it());
    };
  }, []);
  useEscape(view.isDictating, () => act("cancelDictation"));
  useEscape(view.isRecording, () => act("cancelRecording"));

  const type = (event) => {
    setText(event.target.value);
    act("type", { bot: bot.id, text: event.target.value });
  };
  const press = (event) => {
    // In WebKit the Enter that ends a composition comes after it, and only has this old code to tell.
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (canSend) act("submit");
  };
  const paste = (event) => {
    const images = [...event.clipboardData.files].filter((it) => it.type.startsWith("image/"));
    if (!images.length) return;
    event.preventDefault();
    if (canAttach) images.forEach(pasteImage);
  };

  return html`<div class="composer">
    ${draft.problem ? html`<${Notice} text=${draft.problem} dismiss=${() => act("dismissDraftProblem")} />`
      : needsConnection ? html`<div class="tip"><span>Connect to T3 Code to send images.</span><button class="push" onClick=${() => openWindow("settings")}>Settings…</button></div>`
      : isRemote && html`<div class="tip center">Choose a thread on this ${isMac ? "Mac" : "computer"} to send images.</div>`}
    <div class=${`box ${isDropping ? "dropping" : ""}`}>
      ${draft.images.length > 0 && html`<${Images} images=${draft.images} disabled=${draft.isSending} onRemove=${(id) => act("removeImage", { id })} />`}
      <div class="writing">
        <textarea ref=${field} rows="1" aria-label="Message" value=${shown} readonly=${draft.isSending || isDictating} onInput=${type} onKeyDown=${press} onPaste=${paste} />
        ${!shown && html`<span aria-hidden="true">${view.isDictating ? view.status : `Message ${contact?.name ?? bot.name}…`}</span>`}
      </div>
      <div class="controls">
        ${draft.isImporting ? html`<${Spinner} size=${32} label="Adding images" />` : html`<${Round} icon="clip" label="Attach Images" disabled=${!canAttach} onClick=${pickImages} />`}
        ${(view.contacts.length > 0 || contact) && html`<${ContactPicker} view=${view} bot=${bot} />`}
        <i />
        ${view.isDictating ? html`<${DictationControls} view=${view} />`
          : view.phase.is === "thinking" || view.phase.is === "speaking" ? html`<${Round} icon="stop" kind="prominent" label="Stop" help="Stop reply" onClick=${() => act("stop")} />`
          : html`${view.canDictate && html`<${Round} icon="mic" label="Dictate" help="Dictate into this message" onClick=${() => act("startDictation")} />`}
            <${Round} icon="up" kind=${canSend ? "prominent" : ""} label="Send Message" help="Send Message (Return)" disabled=${!canSend} onClick=${() => act("submit")} />`}
      </div>
    </div>
  </div>`;
}

function ContactPicker({ view, bot }) {
  const { contact, contacts } = view, button = useRef(), [isOpen, setOpen] = useState(false);
  const machines = [...new Set(contacts.map((it) => it.machine))];
  const isCurrent = (it) => contact?.thread.id === it.thread.id && contact.thread.environment === it.thread.environment;
  const choose = (thread) => {
    setOpen(false);
    act("talkTo", { thread });
  };
  const row = (name, isChosen, thread) => html`<button role="menuitemradio" aria-checked=${isChosen} autofocus=${isChosen} onClick=${() => choose(thread)}>
    <i>${isChosen && html`<${Icon} name="check" size=${12} line=${2} />`}</i><span>${name}</span></button>`;
  return html`
    <button class=${`contact ${contact ? "chosen" : ""}`} ref=${button} disabled=${!view.isUsable || view.draft.isSending} aria-haspopup="menu" aria-expanded=${isOpen}
      title=${contact ? `Talking to ${contact.name} · ${contact.machine}` : "Talk to a thread by name"}
      aria-label=${`Talking to ${contact?.name ?? bot.name}. Choose thread.`} onClick=${() => setOpen(true)}>
      <${Icon} name=${contact ? "thread" : "threads"} size=${13} /><${Middle} text=${contact?.name ?? "Threads"} /><${Icon} name="down" size=${9} />
    </button>
    ${isOpen && html`<${Dialog} by=${button.current} label="Threads" onClose=${() => setOpen(false)}>
      <div class="menu" role="menu" onKeyDown=${onArrows}>
        ${contact ? row(`Back to ${bot.name}`, false, null) : row(bot.name, true, null)}
        ${machines.map((machine) => html`<div role="group" aria-label=${machine}>
          <h6>${machine}</h6>
          ${contacts.filter((it) => it.machine === machine).map((it) => row(it.name, isCurrent(it), it.thread))}
        </div>`)}
      </div>
    </${Dialog}>`}`;
}
