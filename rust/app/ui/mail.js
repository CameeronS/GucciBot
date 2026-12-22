// The user's mail and calendar in chat: what bots looked up or wrote, and new mail. Strangers write mail and invitations, so
// all of it is shown as plain text, never as Markdown, links or tags.
import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Icon } from "./icons.js";
import { Shown, Spinner } from "./parts.js";

const services = {
  gmail: { name: "Gmail", by: "Google", sent: "Look in Sent in Gmail" },
  outlook: { name: "Outlook", by: "Microsoft", sent: "Look in Sent Items in Outlook" },
};

/** How long the buttons stay off after the cards changed or moved, so a click meant for another one can't send an email. */
const settling = 600;

const when = (at) => new Date(at).toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** When an event is, on this computer's clock. A day without a time is that day everywhere. */
function span({ start, end, isAllDay }) {
  const [from, to] = [start, end].map((it) => isAllDay ? new Date(`${it}T00:00`) : new Date(it));
  if ([from, to].some((it) => Number.isNaN(it.getTime()))) return `${start} – ${end}`;
  const thisYear = new Date().getFullYear(), isOneDay = from.toDateString() === to.toDateString();
  const day = (it) => it.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short", ...(it.getFullYear() !== thisYear && { year: "numeric" }) });
  const time = (it) => it.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (isAllDay) return isOneDay ? `${day(from)}, all day` : `${day(from)} – ${day(to)}, all day`;
  return isOneDay ? `${day(from)}, ${time(from)} – ${time(to)}` : `${day(from)}, ${time(from)} – ${day(to)}, ${time(to)}`;
}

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
    ${mail.news.length > 0 && html`<${News} news=${mail.news} />`}
    ${cards.map((card) => html`<${Card} key=${card.id} card=${card} from=${mail[card.service]?.email} isReady=${settled === layout} />`)}
  </div>`;
}

const Head = ({ title, icon = "mail", isBusy, onClose }) => html`<div class="asking" role="status">
  <i class="tile" aria-hidden="true">${isBusy ? html`<${Spinner} size=${16} />` : html`<${Icon} key=${icon} name=${icon} size=${13} />`}</i>
  <strong>${title}</strong>
  ${onClose && html`<button class="tool" aria-label=${`Close: ${title}`} title="Close" onClick=${onClose}><${Icon} name="cross" size=${11} /></button>`}
</div>`;

/** Names the service once when it's all from one, and otherwise on each letter. */
function News({ news }) {
  const isOne = news.every((it) => it.service === news[0].service), title = isOne ? `New mail in ${services[news[0].service].name}` : "New mail";
  return html`<section class="approval" aria-label=${title}>
    <${Head} title=${title} onClose=${() => act("dismissNewMail")} />
    <${Letters} letters=${news} isMixed=${!isOne} />
  </section>`;
}

const Letters = ({ letters, isMixed }) => html`<ul class="letters">
  ${letters.map((it) => html`<li key=${`${it.service} ${it.id}`}><span>${isMixed && `${services[it.service].name} · `}<${Shown} text=${it.from} /></span><time>${when(it.at)}</time><strong><${Shown} text=${it.subject || "No subject"} /></strong></li>`)}
</ul>`;

const Events = ({ events }) => html`<ul class="letters">
  ${events.map((it) => html`<li key=${it.id}><span>${span(it)}</span><strong><${Shown} text=${it.title || "No title"} /></strong>
    ${(it.place || it.who) && html`<small>${it.place && html`<${Shown} text=${it.place} />`}${it.place && it.who && " · "}${it.who && html`<${Shown} text=${it.who} />`}</small>`}</li>`)}
</ul>`;

/** What an answer came from, folded away. */
const Read = ({ count, one, children }) => count > 0 && html`<details>
  <summary><${Icon} name="chevron" size=${11} />${count === 1 ? `1 ${one} read` : `${count} ${one}s read`}</summary>
  ${children}
</details>`;

function Card({ card, from, isReady }) {
  const { id, service, note } = card, { name } = services[service], close = () => act("dismissMail", { id });
  if (note.is === "draft") return html`<${Draft} id=${id} service=${service} from=${from} note=${note} isReady=${isReady} onClose=${close} />`;
  if (note.is === "event") return html`<${Event} id=${id} service=${service} from=${from} note=${note} isReady=${isReady} onClose=${close} />`;
  if (note.is === "looking") {
    const place = note.what === "calendar" ? `your ${name} calendar` : name;
    return html`<section class="approval" aria-label=${`Looking in ${place}`}>
      <${Head} title=${`Looking in ${place}…`} icon=${note.what === "calendar" ? "calendar" : "mail"} isBusy onClose=${close} />
      ${note.search && html`<p><${Shown} text=${note.search} /></p>`}
    </section>`;
  }
  if (note.is === "failed") return html`<section class="approval failed" aria-label=${name}>
    <${Head} title=${`Couldn’t look in ${name}`} icon="warning" onClose=${close} />
    <p><${Shown} text=${note.why} /></p>
  </section>`;
  const { letters, events = [] } = note;
  return html`<section class="approval" aria-label=${`From ${name}`}>
    <${Head} title=${`From ${name}`} icon=${events.length && !letters.length ? "calendar" : "mail"} onClose=${close} />
    <p class="answer selectable"><${Shown} text=${note.text} /></p>
    <${Read} count=${letters.length} one="email"><${Letters} letters=${letters} /></${Read}>
    <${Read} count=${events.length} one="event"><${Events} events=${events} /></${Read}>
  </section>`;
}

const stages = {
  email: { ready: "Send this email?", sending: "Sending…", sent: "Email sent", unsure: "This email may have been sent", failed: "Email not sent" },
  event: { ready: "Add this to your calendar?", sending: "Adding…", sent: "Added to your calendar", unsure: "This event may have been added", failed: "Event not added" },
};
const icons = { sent: "check", unsure: "warning", failed: "warning" };

/** Whether everything that goes out has been on the screen: each `data-part`, and the end of the longest one. */
function useSeen(place) {
  const [isSeen, setSeen] = useState(false);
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
  return isSeen;
}

/** Something that leaves this computer when the user clicks `verb`, and only then. It shows exactly what does. */
function Outgoing({ titles, stage, unsure, verb, act: go, isReady, onClose, children }) {
  const place = useRef(), isSeen = useSeen(place), canGo = stage.is === "ready" || stage.is === "failed";
  // The second click of a double-click was meant for what was here before, such as a dialog that closed.
  const press = (event) => event.detail < 2 && go();
  return html`<section class="approval" data-stage=${stage.is} ref=${place} aria-label=${titles[stage.is]}>
    <${Head} title=${titles[stage.is]} icon=${icons[stage.is] ?? (titles === stages.event ? "calendar" : "mail")} isBusy=${stage.is === "sending"} onClose=${!canGo && stage.is !== "sending" && onClose} />
    ${stage.is === "failed" && html`<p class="trouble" role="alert"><${Shown} text=${stage.what} /></p>`}
    ${stage.is === "unsure" && html`<p class="trouble" role="alert">${unsure}</p>`}
    ${children}
    ${canGo && html`<div class="answers">
      ${!isSeen && html`<small>Scroll through all of it to ${verb.toLowerCase()}</small>`}
      <button type="button" class="push large" disabled=${!isReady} onClick=${onClose}>Discard</button>
      <button type="button" class="push large default" disabled=${!isReady || !isSeen} onClick=${press}>${stage.is === "failed" ? "Try again" : verb}</button>
    </div>`}
  </section>`;
}

/** Whose account it goes out from. There can be two. */
const From = ({ service, email }) => html`<dt>From</dt><dd class="selectable">${email && html`<${Shown} text=${email} /> · `}${services[service].name}</dd>`;
const People = ({ people }) => html`<dd class="people selectable">${people.map((it) => html`<div key=${it} data-part><${Shown} text=${it} /></div>`)}</dd>`;
const Words = ({ text, label }) => html`<pre class="input selectable" tabindex="0" role="group" aria-label=${label}><${Shown} text=${text} /><span class="end" /></pre>`;

function Draft({ id, service, from, note: { to, subject, body, stage }, isReady, onClose }) {
  const { by, sent } = services[service];
  return html`<${Outgoing} titles=${stages.email} stage=${stage} verb="Send" act=${() => act("sendMail", { id })} isReady=${isReady} onClose=${onClose}
      unsure=${`${by} didn’t confirm it. ${sent} before you send it again.`}>
    <dl class="envelope">
      <${From} service=${service} email=${from} />
      <dt>To</dt><${People} people=${to} />
      <dt>Subject</dt><dd class="selectable" data-part>${subject ? html`<${Shown} text=${subject} />` : html`<i>No subject</i>`}</dd>
    </dl>
    <${Words} text=${body} label="Message" />
  </${Outgoing}>`;
}

function Event({ id, service, from, note, isReady, onClose }) {
  const { title, place, guests, notes, stage } = note, { name, by } = services[service];
  return html`<${Outgoing} titles=${stages.event} stage=${stage} verb="Add" act=${() => act("addEvent", { id })} isReady=${isReady} onClose=${onClose}
      unsure=${`${by} didn’t confirm it. Look in your calendar in ${name} before you add it again.`}>
    <dl class="envelope">
      <dt>Title</dt><dd class="selectable" data-part>${title ? html`<strong><${Shown} text=${title} /></strong>` : html`<i>No title</i>`}</dd>
      <dt>When</dt><dd class="selectable" data-part>${span(note)}</dd>
      ${place && html`<dt>Where</dt><dd class="selectable" data-part><${Shown} text=${place} /></dd>`}
      ${guests.length > 0 && html`<dt>Guests</dt><${People} people=${guests} />`}
      <dt>Calendar</dt><dd class="selectable">${from && html`<${Shown} text=${from} /> · `}${name}</dd>
    </dl>
    ${notes && html`<${Words} text=${notes} label="Notes" />`}
    ${guests.length > 0 && stage.is === "ready" && html`<p>${by} sends ${guests.length === 1 ? "your guest" : "your guests"} an invitation when you add it.</p>`}
  </${Outgoing}>`;
}
