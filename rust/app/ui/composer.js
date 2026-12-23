// Where the user writes a message.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, onDropping, pasteImage, pickImages, tryAct, usePlace } from "./app.js";
import { Icon } from "./icons.js";
import { Images } from "./images.js";
import { ComposeGuide } from "./compose-guide.js";
import { PromptLabel, DictationControls, Failed, grow, HangUpButton, isDirect, isMac, MicrophoneButton, MuteButton, Notice, Round, Shown, SoundLevel, Spinner, taskRunners, useEscape } from "./parts.js";
import { projectMention, useSkills } from "./skill-input.js";
import { Mirror, useTags } from "./tags.js";

/** Six lines. */
const most = 132;

/** What the user wrote that its home doesn't have yet, by whose chat it is: a home and a bot. So it outlives a look at other
 * bots, and never goes to them. It `isOnItsWay` until the home answers, and `isHeld` if it's sent as soon as that can be.
 * `images` are the ids of its pictures, which only the home has. With a `revision` it's what the home had with that one. */
const unsent = new Map();

/** `whose` says which bot of which home this is for. `away` is the home that can't be reached now. What's written then stays here, and what's sent waits until it's back. */
export function Composer({ view, bot, whose, away, canAttach, open, settings, onConnect }) {
  const { draft, contact } = view, field = useRef(), kept = () => unsent.get(whose);
  const [text, setText] = useState(kept()?.text ?? draft.text), [isDropping, setDropping] = useState(false);
  const needsConnection = draft.images.length > 0 && !view.isConnected && (!isDirect(view) || contact);
  const isRemote = draft.images.length > 0 && contact?.thread.environment != null;
  const [isHeld, setHeld] = useState(!!kept()?.isHeld), place = usePlace();
  /** How many pictures its home doesn't have any more. */
  const [lost, setLost] = useState(0);
  const isEmpty = !draft.images.length && !text.trim();
  const isDictating = draft.dictation != null;
  const canDictateSoon = ["opening", "loading"].includes(view.phase.is) && view.hasMicrophone && !view.isHandsFree;
  const busy = view.phase.is === "thinking" || view.phase.is === "speaking";
  const canSend = !isEmpty && !draft.isSending && !draft.isImporting && !isDictating && !isHeld && view.canSubmit && !needsConnection && !isRemote;
  const keep = (more) => {
    // While it's away or just started, the home can't say which pictures these words are with.
    const images = (away || isHeld) && kept()?.images || draft.images.map(({ id }) => id);
    unsent.set(whose, { text, images, ...more });
    return kept();
  };
  const hold = (isHeld) => {
    keep({ isHeld, asked: view.asked });
    setHeld(isHeld);
  };
  /** Gives the home what's in the field. What doesn't get there stays for later. */
  const give = async (how, what, text, more) => {
    const edit = keep({ text, isOnItsWay: true, revision: more?.revision });
    const isThere = await how(what, { bot: bot.id, text, ...more });
    edit.isOnItsWay = false;
    if (isThere && kept() === edit) unsent.delete(whose);
  };
  // It's still in the field when that fails, so there's nothing to tell yet.
  const type = (text) => give((...what) => tryAct(...what).then(() => true, () => false), "type", text);
  /** The message goes along, so nothing older is sent in its place. So does what the bot asked them by then, or their words
   * could answer something else that it asks meanwhile. With a `turn` the bot hears it in the middle of that. */
  const submit = (turn = null, asked = view.asked) => {
    setLost(0);
    give(act, "submit", text, { revision: draft.revision, turn, asked });
  };
  const send = () => away ? hold(true) : submit();
  const canSteer = (images, words = text) => view.canSteer && !words.trimStart().startsWith("/notion ") && (!images.length || isDirect(view));
  const queueHelp = canSteer(draft.images) ? `Queue (Enter) · Send now (${isMac ? "⌘" : "Ctrl+"}Enter)` : "Queue Message (Return)";
  const showsSend = !isEmpty || (!busy && (view.onlyShows || draft.isSending || draft.queued.length > 0));
  // Only what the user does moves the buttons, not a draft that was there already.
  const atFirst = useRef(showsSend);
  if (atFirst.current !== showsSend) atFirst.current = null;
  const space = isDictating && draft.dictation && text && !/\s$/.test(text) ? " " : "";
  const shown = isDictating ? text + space + draft.dictation : text;

  const projects = !contact && projectMention(text);
  const choices = projects ? (view.localProjects ?? []).map((name, i) => ({ id: i, name, project: true })) : view.bots;
  const tags = useTags({ field, bots: choices, botId: bot.id, groups: view.groups, projects: !!projects,
    isOff: draft.isSending || isDictating, first: open === "tag" && draft.text });

  const skills = useSkills({ field, botId: bot.id, chat: { text: shown },
    runner: contact || draft.isSending || isDictating || settings ? null : taskRunners[view.agents?.runner] ?? "GucciBot" });
  const menus = { ...skills.field, ...(!skills.menu && tags.field), onBlur: () => { tags.field.onBlur(); skills.close(); } };

  // The user's own typing is in the field already, so only what the app changed goes in.
  const taken = useRef({ revision: draft.revision, wasDictating: isDictating });
  useLayoutEffect(() => {
    const { revision, wasDictating } = taken.current, input = field.current;
    taken.current = { revision: draft.revision, wasDictating: isDictating };
    const isNew = revision !== draft.revision;
    if (isNew && (!kept() || kept().isOnItsWay)) {
      setText(draft.text);
      skills.close();
    }
    if (!wasDictating || isDictating) return;
    input.focus();
    if (document.activeElement !== input || !isNew || !draft.text.startsWith(text)) return;
    // Typed in at once, so Undo removes the dictation in one step.
    input.value = text;
    input.setSelectionRange(text.length, text.length);
    if (draft.text !== text) document.execCommand("insertText", false, draft.text.slice(text.length));
  }, [draft.revision, isDictating]);

  // Its home may start again meanwhile, and doesn't have the draft then.
  useEffect(() => {
    if (away && !kept() && !isEmpty) keep({ revision: draft.revision });
  }, [!!away]);
  // Its home is back. One that just started takes a moment before it can have a message.
  const isBack = !away && (!isHeld || view.canSubmit);
  useEffect(() => {
    if (!isBack) return;
    const mine = kept()?.isOnItsWay ? null : kept();
    const gone = mine?.images.filter((id) => !draft.images.some((it) => it.id === id)) ?? [];
    setHeld(false);
    if (mine?.revision < draft.revision) {
      // It went out after all, and the page hears of that only now.
      unsent.delete(whose);
      setText(draft.text);
    } else if (isHeld && !gone.length) submit(null, mine.asked);
    else if (mine) {
      setLost(gone.length);
      type(mine.text);
    }
  }, [isBack]);
  // One can come while the home hasn't answered an edit yet.
  useEffect(() => {
    if (!away && !isHeld && kept()) kept().images = draft.images.map(({ id }) => id);
  }, [draft.images]);

  useLayoutEffect(() => {
    grow(field.current, most);
    if (isDictating) field.current.scrollTop = field.current.scrollHeight;
  }, [shown, !!skills.skill]);
  // Before the box is drawn without its ring.
  useLayoutEffect(() => field.current.focus({ preventScroll: true }), []);
  useEffect(() => {
    const stop = onDropping(setDropping);
    const resize = () => grow(field.current, most);
    addEventListener("resize", resize);
    return () => {
      removeEventListener("resize", resize);
      stop?.then((it) => it());
    };
  }, []);
  useEscape(!settings && view.isDictating, () => act("cancelDictation"));
  useEscape(!settings && view.isRecording, () => act("cancelRecording"));

  const write = (event) => {
    setText(event.target.value);
    tags.onInput(event);
    skills.onInput(event);
    if (away) keep({ text: event.target.value });
    else type(event.target.value);
  };
  const press = (event) => {
    if (tags.onKeyDown(event) || skills.onKeyDown(event)) return;
    // In WebKit the Enter that ends a composition comes after it, and only has this old code to tell.
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (!canSend) return;
    if (!away && (event.metaKey || event.ctrlKey) && canSteer(draft.images)) submit(view.turn);
    else send();
  };
  const paste = (event) => {
    const images = [...event.clipboardData.files].filter((it) => it.type.startsWith("image/"));
    if (!images.length) return;
    event.preventDefault();
    if (canAttach) images.forEach(pasteImage);
  };
  // The field is only as tall as its text, so a click next to it in the box would take the caret away.
  const aim = (event) => {
    if (event.target.closest("textarea, button, dialog")) return;
    event.preventDefault();
    field.current.focus({ preventScroll: true });
  };

  // Its home has the picture until it says otherwise, so what waits only goes out once they press Send again.
  const removeImage = async (id) => {
    const stay = () => {
      if (kept()) kept().isHeld = false;
      setHeld(false);
    };
    if (kept()) kept().images = kept().images.filter((it) => it !== id);
    stay();
    if (!await act("removeImage", { id })) stay();
  };

  return html`<div class="composer">
    <div class="held" role="status">${isHeld && (away ? away.isShown : !view.canSubmit) && html`<${Icon} name="clock" size=${13} /><span>Sends when ${away ? `${away.name} is back` : `${bot.name} is ready`}.</span><button class="link" onClick=${() => { hold(false); field.current.focus(); }}>Don’t send</button>`}</div>
    ${draft.isSending && html`<div class="sending" role="status"><${Spinner} size=${14} label="Sending" />Sending to ${contact?.name ?? bot.name}…</div>`}
    ${draft.queued.length > 0 && html`<section class="queue" data-paused=${draft.isPaused} aria-label="Queued messages">
      <div><${Icon} name=${draft.isPaused ? "pause" : "chat"} size=${14} /><strong>${draft.isPaused ? "Queue paused" : "Queued"} · ${draft.queued.length}</strong>
        ${draft.isPaused && html`<button class="words" onClick=${() => act("resumeQueue", { bot: bot.id })}>Resume</button>`}
      </div>
      ${draft.queued.map(({ id, text, images, contact }) => html`<div key=${id}>
        <span title=${text}>${contact && html`<strong>${contact.name} · </strong>`}${images.length > 0 && html`<${Icon} name="clip" size=${12} /> ${images.length} `}${text}</span>
        ${draft.steering === id ? html`<${Spinner} size=${24} label="Sending message" />`
          : html`${canSteer(images, text) && html`<button class="words" onClick=${() => act("steer", { bot: bot.id, id, turn: view.turn })}>Send now</button>`}
            <button aria-label="Edit" disabled=${!isEmpty || draft.isImporting || draft.isSending || isDictating}
              title=${!isEmpty ? "Clear the draft to edit this message" : "Move to draft"}
              onClick=${() => { act("editQueued", { id }); field.current.focus(); }}><${Icon} name="edit" size=${11} /></button>
            <button aria-label="Remove" title="Remove" onClick=${() => act("removeQueued", { id })}><${Icon} name="cross" size=${12} /></button>`}
      </div>`)}
    </section>`}
    ${draft.problem ? html`<${Notice} text=${draft.problem} dismiss=${() => act("dismissDraftProblem")} />`
      : lost && !draft.images.length ? html`<${Notice} dismiss=${() => setLost(0)}
          text=${`${place} doesn’t have the ${lost === 1 ? "image" : "images"} for this message any more. Attach ${lost === 1 ? "it" : "them"} again before you send this.`} />`
      : needsConnection && place !== "this computer" ? html`<div class="tip center">To send images, connect T3 Code on ${place}, where your bots live.</div>`
      : needsConnection ? html`<div class="tip"><span>Connect to T3 Code to send images.</span><button class="push" onClick=${onConnect}>Connect…</button></div>`
      : isRemote && html`<div class="tip center">Images can only go to threads on this ${isMac ? "Mac" : "computer"}.</div>`}
    <${Failed} />
    <div class=${`box ${isDropping ? "dropping" : ""}`} onMouseDown=${aim}>
      ${tags.menu}${skills.menu}
      ${draft.images.length > 0 && html`<${Images} images=${draft.images} disabled=${draft.isSending} onRemove=${removeImage} />`}
      <div class="writing">
        <${Mirror} field=${field} text=${shown} bots=${view.bots} skill=${skills.skill} skills=${skills.inline}
          projectNames=${projects ? view.localProjects ?? [] : null} readOnly=${draft.isSending || isDictating || isHeld} />
        <textarea ref=${field} rows="1" aria-label="Message" value=${shown} readonly=${draft.isSending || isDictating || isHeld} onInput=${write} onKeyDown=${press} onPaste=${paste} ...${menus} />
        ${!shown && html`<span aria-hidden="true">${view.isDictating ? view.status : `Message ${contact?.name ?? bot.name}…`}</span>`}
      </div>
      ${isDropping && canAttach && html`<div class="drop"><${Icon} name="photo" size=${15} />Drop to attach</div>`}
      <div class=${`controls ${atFirst.current === null ? "moves" : ""}`}>
        ${draft.isImporting ? html`<${Spinner} size=${34} label="Adding images" />` : html`<${Round} icon="clip" label="Attach Images" disabled=${!canAttach} onClick=${pickImages} />`}
        ${!contact && !settings && !draft.isSending && !isDictating && !view.isDictating && html`<${ComposeGuide}
          key=${JSON.stringify([bot.id, view.agents?.runner, draft.revision])}
          view=${view} bot=${bot} field=${field} text=${text} />`}
        <i />
        ${view.isDictating ? html`${view.phase.is === "dictating" && html`<${SoundLevel} bot=${bot} />`}<${DictationControls} view=${view} />`
          : html`${busy ? html`<${Round} icon="stop" kind=${showsSend ? "stop" : "prominent"} label="Stop" help="Stop reply" onClick=${() => act("stop", { bot: bot.id, turn: view.turn })} />`
              : (view.canDictate || canDictateSoon) && html`<${Round} icon="mic" label="Dictate" help="Dictate into this message" disabled=${canDictateSoon} onClick=${() => act("startDictation")} />`}
            ${view.isHandsFree ? html`<span class="pair"><${MuteButton} view=${view} size=${34} /><${HangUpButton} size=${34} /></span>`
              : view.onlyShows ? null
              : !view.hasMicrophone ? html`<${MicrophoneButton} size=${34} />`
              : html`<${Round} icon="voice" kind=${busy || showsSend ? "" : "prominent voice"} label="Start Hands-free" help="Start a hands-free call"
                  disabled=${!view.isUsable} onClick=${() => act("startCall")} />`}
            ${showsSend && (busy ? html`
              ${canSteer(draft.images) && html`<button class="push large" disabled=${!canSend} title=${queueHelp} onClick=${() => submit(view.turn)}>Send now</button>`}
              <button class="push large default" disabled=${!canSend} title=${queueHelp} onClick=${send}>Queue</button>`
              : html`<${Round} icon="up" kind="send" label="Send Message"
                  help=${away?.isShown ? `Send when ${away.name} is back (Return)` : "Send Message (Return)"} disabled=${!canSend} onClick=${send} />`)}`}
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
  const written = useRef(), [isReady, setReady] = useState(false), [isLong, setLong] = useState(false);
  const { thread, request, title, tool, input, about, note, always } = approval;
  const caption = `approval-always-${request}`;
  useLayoutEffect(() => {
    setLong(written.current.scrollHeight > written.current.clientHeight);
    const wait = setTimeout(() => setReady(true), settling);
    return () => clearTimeout(wait);
  }, []);
  // Always this card's own request. Answering one that's no longer open does nothing.
  const decide = (answer) => act("decide", { thread, request, answer });
  return html`<section class="approval permission" tabindex="-1" aria-label=${`${title} asks to use ${tool}`}>
    <${PromptLabel} icon="lock">Permission requested<//>
    <div class="asking" role="alert">
      <span><strong><${Shown} text=${title} /></strong> asks to use <strong><${Shown} text=${tool} /></strong></span>
      ${more > 0 && html`<small>${more} more waiting</small>`}
    </div>
    ${about && html`<p><${Shown} text=${about} /></p>`}
    ${note && html`<p class="note"><${Icon} name="info" size=${12} /><span><${Shown} text=${note} /></span></p>`}
    <pre class="input selectable" ref=${written} tabindex="0" role="group" aria-label="Input"><${Shown} text=${input} /></pre>
    ${isLong && html`<small>Scroll to read all of it</small>`}
    ${always && html`<small id=${caption}>Always allow: <${Shown} text=${always} /></small>`}
    <div class="answers">
      <button type="button" class="push large deny" disabled=${!isReady} onClick=${() => decide("deny")}>Deny</button>
      ${always && html`<button type="button" class="push large" disabled=${!isReady} aria-describedby=${caption} onClick=${() => decide("always")}>Always allow</button>`}
      <button type="button" class="push large default" disabled=${!isReady} onClick=${() => decide("once")}>Allow once</button>
    </div>
  </section>`;
}
