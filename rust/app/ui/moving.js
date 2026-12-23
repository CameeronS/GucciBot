// Moving the bots to another home: what the user reads before, how it goes, and how it ended. See docs/homes.md.
import { html, useEffect, useState } from "./preact.js";
import { endMove, lookAtMove, moveBots, otherHome } from "./app.js";
import { useAsk } from "./homes.js";
import { Icon } from "./icons.js";
import { Dialog, Shown, Turning } from "./parts.js";
import { Trouble } from "./plugin-parts.js";

const and = (names) => new Intl.ListFormat("en-GB", { type: "conjunction" }).format(names);
const isOver = (moving) => !moving || ["done", "failed"].includes(moving.is);
const nameOf = (homes, id) => homes.list.find((it) => it.id === id)?.name ?? "this computer";
const first = (text) => text[0].toUpperCase() + text.slice(1);

/** Takes the bots of the home in use to this one, which is `this` or the id of another. Both have to be there for it. */
export function MoveButton({ homes, to }) {
  const [isOpen, setOpen] = useState(false), from = otherHome(homes), target = homes.list.find(({ id }) => id === to);
  const isThere = (home) => !home || home.standing.is === "connected";
  if (to === homes.current || !isThere(from) || !isThere(target) || !isOver(homes.moving)) return null;
  return html`<button class="link move-bots" aria-label=${`Move my bots to ${nameOf(homes, to)}`} onClick=${() => setOpen(true)}>${to === "this" ? "Move my bots here…" : "Move my bots there…"}</button>
    ${isOpen && html`<${MoveDialog} homes=${homes} from=${homes.current} to=${to} onClose=${() => setOpen(false)} />`}`;
}

const Point = ({ icon, children }) => html`<li><${Icon} name=${icon} size=${14} /><span>${children}</span></li>`;

function MoveDialog({ homes, from, to, onClose }) {
  const [look, setLook] = useState(null), [trouble, ask, isBusy] = useAsk();
  const there = nameOf(homes, to), here = nameOf(homes, from), check = () => ask(lookAtMove(from, to).then(setLook));
  useEffect(() => { check(); }, []);
  const move = () => ask(moveBots(from, to, look.partly.length > 0).then(onClose));
  const canMove = look && !look.busy && look.bots.length > 0;
  return html`<${Dialog} label=${`Move your bots to ${there}?`} onClose=${onClose}>
    <div class="move" aria-busy=${isBusy}>
      <h4>Move your bots to <${Shown} text=${there} />?</h4>
      ${look ? html`<${Terms} look=${look} here=${here} there=${there} />` : isBusy && html`<p class="move-wait" role="status"><${Turning} />Looking at your bots…</p>`}
      <${Trouble} text=${trouble || look?.busy || look?.partly.length > 0 && `Not all of the chat with ${and(look.partly)} in T3 Code can be read now. Open T3 Code on ${here} and check again, or move without the rest.`} />
      <div class="move-ways">
        <button class="push large" autofocus onClick=${onClose}>${look && !canMove ? "Close" : "Cancel"}</button>
        ${(trouble || look?.busy || look?.partly.length > 0) && html`<button class="push large" disabled=${isBusy} onClick=${check}>Check again</button>`}
        ${canMove && html`<button class="push large default" disabled=${isBusy} onClick=${move}>${look.partly.length ? "Move anyway" : "Move"}</button>`}
      </div>
    </div>
  </${Dialog}>`;
}

/** What goes, what doesn't and what stays. */
function Terms({ look: { bots, staying, secrets, services, otherClock }, here, there }) {
  if (!bots.length) return html`<p>${staying.length ? `The bots on ${here} are only copies. They live on another computer.` : `There are no bots on ${here}.`}</p>`;
  const who = bots.length > 4 ? `Your ${bots.length} bots` : and(bots), one = bots.length === 1;
  return html`<p><${Shown} text=${`${who} ${one ? "goes" : "go"} there with all chats, also the archived ones, and everything else about ${one ? "it" : "them"}, such as rounds, skills and notes.`} /></p>
    <ul>
      <${Point} icon="home">From then on ${one ? "it works" : "they work"} only on <${Shown} text=${there} />${one ? "" : ", each"} in a new conversation that knows the old one.</${Point}>
      <${Point} icon="copy"><${Shown} text=${first(here)} /> keeps a copy of ${one ? "it and its" : "them and their"} chats, for you to read.</${Point}>
      ${services.length > 0 && html`<${Point} icon="link">Sign-ins don’t go. Sign in to ${and(services)} on <${Shown} text=${there} />.</${Point}>`}
      ${secrets.length > 0 && html`<${Point} icon="lock">Secrets don’t go. Add ${and(secrets)} to the Vault on <${Shown} text=${there} />.</${Point}>`}
      <${Point} icon="folder">Files in the bots’ folders stay on ${here}.</${Point}>
      ${otherClock && html`<${Point} icon="clock">Rounds go by the clock of <${Shown} text=${there} />, which is set to another time zone.</${Point}>`}
      ${staying.length > 0 && html`<${Point} icon="info">${and(staying)} ${staying.length === 1 ? "stays, as it lives" : "stay, as they live"} on another computer.</${Point}>`}
    </ul>`;
}

/** What to say about it, until the user has read how it ended. */
function wordsOf(homes) {
  const { is, why, missing = [], from, to } = homes.moving, there = nameOf(homes, to);
  const away = homes.list.find(({ id, standing }) => [from, to].includes(id) && standing.is !== "connected");
  if (is === "done") return { title: `Your bots live on ${there} now`, about: missing.length > 0 && `They use folders that aren’t on ${there}: ${and(missing)}. Copy them there, or choose others in the bots’ settings and rounds.` };
  if (is === "failed") return { title: "Your bots didn’t move, and nothing has changed", about: why };
  if (is === "waiting") return { title: `Your bots are on their way to ${there}`, about: away ? `They arrive once ${away.name} can be reached. This goes on by itself.` : `${why} This goes on by itself.` };
  return { title: `Moving your bots to ${there}…`, about: is === "finishing" ? "Almost done." : is === "packing" ? "Getting everything ready. Nobody can talk to them until this is done." : "Nobody can talk to them until this is done." };
}

/** How the move goes and how it ended, over the chat or a page of the settings. */
export function MoveNote({ homes }) {
  const [trouble, ask] = useAsk(), moving = homes?.moving, { is, part = 0 } = moving ?? {};
  if (!moving) return html`<div class="asks" role="status" />`;
  const { title, about } = wordsOf(homes), canStop = ["packing", "sending"].includes(is);
  return html`<div class="asks" role="status"><div class="ask moving" data-is=${is}>
    ${is === "done" ? html`<${Icon} name="done" size=${16} />` : is === "failed" ? html`<${Icon} name="warning" size=${16} />` : html`<${Turning} />`}
    <div class="ask-about"><strong><${Shown} text=${title} /></strong>${about && html`<small><${Shown} text=${about} /></small>`}</div>
    ${canStop && html`<button class="push" onClick=${() => ask(endMove())}>Stop</button>`}
    ${isOver(moving) && html`<button class="push" onClick=${() => ask(endMove())}>OK</button>`}
    ${canStop && html`<div class="progress" role="progressbar" aria-label="Moved so far" aria-valuenow=${Math.round(part * 100)} aria-valuemin="0" aria-valuemax="100"><i style=${{ scale: `${part} 1` }} /></div>`}
    <${Trouble} text=${trouble} />
  </div></div>`;
}
