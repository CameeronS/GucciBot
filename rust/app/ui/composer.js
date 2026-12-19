// Where the user writes a message.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, onDropping, openWindow, pasteImage, pickImages } from "./app.js";
import { Icon } from "./icons.js";
import { Images } from "./images.js";
import { Dialog, DictationControls, grow, isDirect, isMac, Middle, Notice, onArrows, Round, Spinner, useEscape } from "./parts.js";
import { Mirror, useTags } from "./tags.js";

/** Six lines, as many as fit in 112. */
const most = 108;

export function Composer({ view, bot, canAttach, open }) {
  const { draft, contact } = view, field = useRef();
  const [text, setText] = useState(draft.text), [isDropping, setDropping] = useState(false);
  const needsConnection = draft.images.length > 0 && !view.isConnected && (!isDirect(view) || contact);
  const isRemote = draft.images.length > 0 && contact?.thread.environment != null;
  const isEmpty = !draft.images.length && !text.trim();
  const isDictating = draft.dictation != null;
  const busy = view.phase.is === "thinking" || view.phase.is === "speaking";
  const canSend = !isEmpty && !draft.isSending && !draft.isImporting && !isDictating && view.canSubmit && !needsConnection && !isRemote;
  const steer = (id) => act("steer", { bot: bot.id, id });
  const canSteer = (images) => view.canSteer && (!images.length || isDirect(view));
  const queueHelp = canSteer(draft.images) ? `Queue (Enter) · Send now (${isMac ? "⌘" : "Ctrl+"}Enter)` : "Queue Message (Return)";
  const space = isDictating && draft.dictation && text && !/\s$/.test(text) ? " " : "";
  const shown = isDictating ? text + space + draft.dictation : text;

  const tags = useTags({ field, bots: view.bots.filter((it) => it.id !== bot.id), isOff: draft.isSending || isDictating, first: open === "tag" && draft.text });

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
    tags.onInput(event);
    act("type", { bot: bot.id, text: event.target.value });
  };
  const press = (event) => {
    if (tags.onKeyDown(event)) return;
    // In WebKit the Enter that ends a composition comes after it, and only has this old code to tell.
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (!canSend) return;
    if ((event.metaKey || event.ctrlKey) && canSteer(draft.images)) steer(null);
    else act("submit", { bot: bot.id });
  };
  const paste = (event) => {
    const images = [...event.clipboardData.files].filter((it) => it.type.startsWith("image/"));
    if (!images.length) return;
    event.preventDefault();
    if (canAttach) images.forEach(pasteImage);
  };

  return html`<div class="composer">
    ${draft.queued.length > 0 && html`<section class="queue" aria-label="Queued messages">
      <div><strong>${draft.isPaused ? "Queue paused" : "Queued"} · ${draft.queued.length}</strong>
        ${draft.isPaused && html`<button onClick=${() => act("resumeQueue", { bot: bot.id })}>Resume</button>`}
      </div>
      ${draft.queued.map(({ id, text, images, contact }) => html`<div key=${id}>
        <span title=${text}>${contact && html`<strong>${contact.name} · </strong>`}${images.length > 0 && html`<${Icon} name="clip" size=${12} /> ${images.length} `}${text}</span>
        ${draft.steering === id ? html`<${Spinner} size=${16} label="Sending message" />`
          : html`${canSteer(images) && html`<button onClick=${() => steer(id)}>Send now</button>`}
            <button disabled=${!isEmpty || draft.isImporting || draft.isSending || isDictating}
              title=${!isEmpty ? "Clear the draft to edit this message" : "Move to draft"}
              onClick=${() => { act("editQueued", { id }); field.current.focus(); }}>Edit</button>
            <button onClick=${() => act("removeQueued", { id })}>Remove</button>`}
      </div>`)}
    </section>`}
    ${draft.problem ? html`<${Notice} text=${draft.problem} dismiss=${() => act("dismissDraftProblem")} />`
      : needsConnection ? html`<div class="tip"><span>Connect to T3 Code to send images.</span><button class="push" onClick=${() => openWindow("settings")}>Settings…</button></div>`
      : isRemote && html`<div class="tip center">Choose a thread on this ${isMac ? "Mac" : "computer"} to send images.</div>`}
    <div class=${`box ${isDropping ? "dropping" : ""}`}>
      ${tags.menu}
      ${draft.images.length > 0 && html`<${Images} images=${draft.images} disabled=${draft.isSending} onRemove=${(id) => act("removeImage", { id })} />`}
      <div class="writing">
        <${Mirror} field=${field} text=${shown} bots=${view.bots} />
        <textarea ref=${field} rows="1" aria-label="Message" value=${shown} readonly=${draft.isSending || isDictating} onInput=${type} onKeyDown=${press} onPaste=${paste} ...${tags.field} />
        ${!shown && html`<span aria-hidden="true">${view.isDictating ? view.status : `Message ${contact?.name ?? bot.name}…`}</span>`}
      </div>
      <div class="controls">
        ${draft.isImporting ? html`<${Spinner} size=${32} label="Adding images" />` : html`<${Round} icon="clip" label="Attach Images" disabled=${!canAttach} onClick=${pickImages} />`}
        ${(view.contacts.length > 0 || contact) && html`<${ContactPicker} view=${view} bot=${bot} />`}
        <i />
        ${view.isDictating ? html`<${DictationControls} view=${view} />`
          : html`${busy ? html`<${Round} icon="stop" kind="prominent" label="Stop" help="Stop reply" onClick=${() => act("stop")} />`
              : view.canDictate && html`<${Round} icon="mic" label="Dictate" help="Dictate into this message" onClick=${() => act("startDictation")} />`}
            ${(!busy || !isEmpty) && html`<${Round} icon="up" kind=${canSend ? "prominent" : ""} label=${busy ? "Queue Message" : "Send Message"}
              help=${busy ? queueHelp : "Send Message (Return)"} disabled=${!canSend} onClick=${() => act("submit", { bot: bot.id })} />`}`}
      </div>
    </div>
  </div>`;
}

/** The oldest thing a bot waits for the user to allow. A new key for each makes a new card, so nothing done to
 * one, such as a click or a focused button, carries over to the next. */
export const Approvals = ({ approvals }) => html`
  <${Approval} key=${JSON.stringify([approvals[0].thread, approvals[0].request])} approval=${approvals[0]} more=${approvals.length - 1} />`;

/** How long the buttons stay off after a card appears, so a click meant for the one before can't answer it. */
const settling = 600;

function Approval({ approval, more }) {
  const place = useRef(), written = useRef(), [isReady, setReady] = useState(false), [isLong, setLong] = useState(false);
  const { thread, request, title, tool, input, about } = approval;
  useLayoutEffect(() => {
    setLong(written.current.scrollHeight > written.current.clientHeight);
    const wait = setTimeout(() => setReady(true), settling);
    return () => {
      clearTimeout(wait);
      // Focus goes nowhere when its button does. The next card itself takes it, where Enter or Space does nothing.
      if (!place.current.contains(document.activeElement)) return;
      setTimeout(() => {
        if (document.activeElement && document.activeElement !== document.body) return;
        (document.querySelector(".approval") ?? document.querySelector("main textarea"))?.focus({ preventScroll: true });
      });
    };
  }, []);
  // Always this card's own request. Answering one that's no longer open does nothing.
  const decide = (allows) => act("decide", { thread, request, allows });
  return html`<section class="approval" ref=${place} tabindex="-1" aria-label=${`${title} asks to use ${tool}`}>
    <div class="asking" role="alert">
      <span><strong><${Shown} text=${title} /></strong> asks to use <strong><${Shown} text=${tool} /></strong></span>
      ${more > 0 && html`<small>${more} more waiting</small>`}
    </div>
    ${about && html`<p><${Shown} text=${about} /></p>`}
    <pre class="input selectable" ref=${written} tabindex="0" role="group" aria-label="Input"><${Shown} text=${input} /></pre>
    <div class="answers">
      ${isLong && html`<small>Scroll to read all of it</small>`}
      <button type="button" class="push large" disabled=${!isReady} onClick=${() => decide(false)}>Decline</button>
      <button type="button" class="push large" disabled=${!isReady} onClick=${() => decide(true)}>Allow once</button>
    </div>
  </section>`;
}

/** Characters that change how text looks or reads without showing themselves: controls, the ones that turn text
 * around, those with no width, and spaces that aren't plain ones. Line breaks and tabs show as they are. */
const hidden = /\r(?!\n)|(?![\n\t\r ])[\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Z}\u034f\u115f\u1160\u3164\uffa0]/gu;

/** Agent's text as text, with every hidden character written out as its code, such as U+202E. */
function Shown({ text }) {
  const parts = [];
  let from = 0;
  for (const found of text.matchAll(hidden)) {
    parts.push(text.slice(from, found.index));
    const code = `U+${found[0].codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`;
    parts.push(html`<span class="hidden" title="Hidden character">${code}</span>`);
    from = found.index + found[0].length;
  }
  parts.push(text.slice(from));
  return parts;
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
