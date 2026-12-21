// The user's Gmail: what bots looked up or wrote, new mail, and the account in Settings. Strangers write mail, so all of
// it is shown as plain text, never as Markdown, links or tags.
import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, pickGmailClient } from "./app.js";
import { Icon } from "./icons.js";
import { isMac, Shown, Spinner } from "./parts.js";

/** How long the buttons stay off after the cards changed or moved, so a click meant for another one can't send an email. */
const settling = 600;

const when = (at) => new Date(at).toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** The mail cards in this bot's chat. New mail is in every chat. */
export function MailCards({ mail, bot }) {
  const cards = mail.cards.filter((card) => card.bot === bot.id), place = useRef();
  const layout = JSON.stringify([bot.id, mail.news.map((it) => it.id), cards.map((card) => [card.id, card.note.is, card.note.stage?.is])]);
  const [settled, setSettled] = useState(null);
  useLayoutEffect(() => {
    // The newest is what they're waiting for, from its start.
    const all = place.current;
    if (!all) return;
    // With a little of the one before it, so it's clear there's more.
    all.scrollTop = all.lastElementChild.offsetTop - all.firstElementChild.offsetTop - 22;
    const look = () => {
      all.toggleAttribute("data-above", all.scrollTop > 1);
      all.toggleAttribute("data-below", all.scrollTop + all.clientHeight < all.scrollHeight - 1);
    };
    look();
    all.addEventListener("scroll", look);
    let wait;
    const watcher = new ResizeObserver(() => {
      look();
      setSettled(null);
      clearTimeout(wait);
      wait = setTimeout(() => setSettled(layout), settling);
    });
    // The chat takes the room that everything below it leaves, so it changes size whenever the cards move.
    watcher.observe(all);
    watcher.observe(all.parentElement.firstElementChild);
    return () => {
      watcher.disconnect();
      all.removeEventListener("scroll", look);
      clearTimeout(wait);
    };
  }, [layout]);
  if (!cards.length && !mail.news.length) return null;
  return html`<div class="mail" ref=${place}>
    ${mail.news.length > 0 && html`<section class="approval" aria-label="New mail">
      <${Head} title="New mail" onClose=${() => act("dismissNewMail")} />
      <${Letters} letters=${mail.news} />
    </section>`}
    ${cards.map((card) => html`<${Card} key=${card.id} card=${card} isReady=${settled === layout} />`)}
  </div>`;
}

const Head = ({ title, icon = "mail", isBusy, onClose }) => html`<div class="asking" role="status">
  <i class="tile" aria-hidden="true">${isBusy ? html`<${Spinner} size=${16} />` : html`<${Icon} key=${icon} name=${icon} size=${13} />`}</i>
  <strong>${title}</strong>
  ${onClose && html`<button class="tool" aria-label=${`Close: ${title}`} title="Close" onClick=${onClose}><${Icon} name="cross" size=${11} /></button>`}
</div>`;

const Letters = ({ letters }) => html`<ul class="letters">
  ${letters.map((it) => html`<li key=${it.id}><span><${Shown} text=${it.from} /></span><time>${when(it.at)}</time><strong><${Shown} text=${it.subject || "No subject"} /></strong></li>`)}
</ul>`;

function Card({ card, isReady }) {
  const { id, note } = card, close = () => act("dismissMail", { id });
  if (note.is === "draft") return html`<${Draft} id=${id} note=${note} isReady=${isReady} onClose=${close} />`;
  if (note.is === "looking") return html`<section class="approval" aria-label="Looking in Gmail">
    <${Head} title="Looking in Gmail…" isBusy onClose=${close} />
    <p><${Shown} text=${note.search} /></p>
  </section>`;
  if (note.is === "failed") return html`<section class="approval failed" aria-label="Gmail">
    <${Head} title="Couldn’t look in your mail" icon="warning" onClose=${close} />
    <p><${Shown} text=${note.why} /></p>
  </section>`;
  return html`<section class="approval" aria-label="From your mail">
    <${Head} title="From your mail" onClose=${close} />
    <p class="answer selectable"><${Shown} text=${note.text} /></p>
    ${note.letters.length > 0 && html`<details>
      <summary><${Icon} name="chevron" size=${11} />${note.letters.length === 1 ? "1 email read" : `${note.letters.length} emails read`}</summary>
      <${Letters} letters=${note.letters} />
    </details>`}
  </section>`;
}

const titles = { ready: "Send this email?", sending: "Sending…", sent: "Email sent", unsure: "This email may have been sent", failed: "Email not sent" };

const icons = { sent: "check", unsure: "warning", failed: "warning" };

/** Exactly what Send sends. Nothing but that button does. */
function Draft({ id, note, isReady, onClose }) {
  const { to, subject, body, stage } = note, place = useRef(), [isSeen, setSeen] = useState(false);
  const canSend = stage.is === "ready" || stage.is === "failed";
  // Nobody can send what hasn't been on the screen: each recipient, the subject and the end of the message.
  useLayoutEffect(() => {
    const cards = place.current.parentElement, left = new Set(place.current.querySelectorAll(".envelope [data-part], .end"));
    const look = () => {
      for (const part of left) {
        const { bottom } = part.getBoundingClientRect();
        const isIn = (box) => bottom > box.top && bottom <= box.bottom + 1;
        if (isIn(cards.getBoundingClientRect()) && isIn(part.parentElement.getBoundingClientRect())) left.delete(part);
      }
      setSeen(!left.size);
    };
    const watcher = new ResizeObserver(look);
    [cards, place.current].forEach((it) => watcher.observe(it));
    // Scrolling doesn't bubble.
    cards.addEventListener("scroll", look, true);
    return () => {
      watcher.disconnect();
      cards.removeEventListener("scroll", look, true);
    };
  }, []);
  // The second click of a double-click was meant for what was here before, such as a dialog that closed.
  const send = (event) => event.detail < 2 && act("sendMail", { id });
  return html`<section class="approval" data-stage=${stage.is} ref=${place} aria-label=${titles[stage.is]}>
    <${Head} title=${titles[stage.is]} icon=${icons[stage.is]} isBusy=${stage.is === "sending"} onClose=${!canSend && stage.is !== "sending" && onClose} />
    ${stage.is === "failed" && html`<p class="trouble" role="alert">${stage.what}</p>`}
    ${stage.is === "unsure" && html`<p class="trouble" role="alert">Google didn’t confirm it. Look in Sent in Gmail before you send it again.</p>`}
    <dl class="envelope">
      <dt>To</dt><dd class="people selectable">${to.map((it) => html`<div key=${it} data-part><${Shown} text=${it} /></div>`)}</dd>
      <dt>Subject</dt><dd class="selectable" data-part>${subject ? html`<${Shown} text=${subject} />` : html`<i>No subject</i>`}</dd>
    </dl>
    <pre class="input selectable" tabindex="0" role="group" aria-label="Message"><${Shown} text=${body} /><span class="end" /></pre>
    ${canSend && html`<div class="answers">
      ${!isSeen && html`<small>Scroll through all of it to send</small>`}
      <button type="button" class="push large" disabled=${!isReady} onClick=${onClose}>Discard</button>
      <button type="button" class="push large default" disabled=${!isReady || !isSeen} onClick=${send}>${stage.is === "failed" ? "Try again" : "Send"}</button>
    </div>`}
  </section>`;
}

const kinds = { important: "Important", primary: "Primary", updates: "Updates", promotions: "Promotions", social: "Social", forums: "Forums" };

/** The account, and whose new mail the user wants to hear about, in Settings. */
export function Gmail({ mail, children }) {
  const { account, watches } = mail, [sender, setSender] = useState("");
  const isOn = account.is === "connected", isWaiting = account.is === "connecting";
  const senders = watches.filter((it) => it.from), other = Object.keys(kinds).filter((kind) => !watches.includes(kind));
  const add = (event) => {
    event.preventDefault();
    if (!sender.trim()) return;
    act("watchMail", { what: { from: sender } });
    setSender("");
  };
  const watched = (what, name) => html`<div class="row" key=${name}><span class="selectable">${name}</span>
    <button class="tool" aria-label=${`Stop watching ${name}`} title="Remove" onClick=${() => act("unwatchMail", { what })}><${Icon} name="cross" size=${11} /></button></div>`;
  return html`
    <section>
      ${children}
      <div class="row account"><span>Account</span>
        ${isOn && html`<span class="connected selectable"><${Icon} name="done" size=${13} />${account.what}</span>`}
        ${isOn || account.is === "broken" ? html`<button class="push" onClick=${() => act("disconnectGmail")}>Disconnect</button>` : null}
        ${!isOn && html`<button class="push" onClick=${() => (isWaiting ? act("cancelGmail") : pickGmailClient())}>${isWaiting ? "Cancel" : "Connect…"}</button>`}
      </div>
      ${account.is === "broken" && html`<div class="row trouble" role="alert"><span>${account.what}</span></div>`}
      <div class="row about">${isWaiting ? "Finish signing in with Google in your browser."
        : isOn ? "Bots never see your mail. Claude Code reads it without any tools, and only you see the answer. Nothing is sent until you click Send."
        : `Choose the client file from your own Google Cloud project. The sign-in is stored in ${isMac ? "Keychain" : "Windows Credential Manager"}.`}</div>
      ${isOn && html`
        <form class="row" onSubmit=${add}><span>Tell me about new mail from</span>
          <input value=${sender} placeholder="anna@example.com" aria-label="Address or domain" maxlength="254" spellcheck="false" autocapitalize="off" onInput=${(event) => setSender(event.target.value)} />
          <button class="push" disabled=${!sender.trim()}>Add</button>
        </form>
        ${senders.map((it) => watched(it, it.from))}
        ${watches.filter((it) => kinds[it]).map((it) => watched(it, kinds[it]))}
        ${other.length > 0 && html`<label class="row"><span>Or a kind of mail</span>
          <span class="choice"><span>Choose…</span><i><${Icon} name="updown" size=${9.5} /></i>
            <select aria-label="Kind of mail" value="" onChange=${(event) => { act("watchMail", { what: event.target.value }); event.target.value = ""; }}>
              <option value="" disabled>Choose…</option>${other.map((kind) => html`<option value=${kind}>${kinds[kind]}</option>`)}
            </select>
          </span></label>`}
        <div class="row about">GucciBot looks every few minutes while it runs, and only for what you add here.</div>`}
    </section>`;
}
