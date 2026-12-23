// The account, for those who want one: signing in, the homes in it, and who asks to join. See docs/homes.md. Without
// `homes.account` there's nothing to sign in to, and nothing here shows.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { addHome, askHome, blockAsk, cancelAsk, cancelSignIn, deleteAccount, dropHome, endSignIn, enterCode, sendCode, signOut, turnDown } from "./app.js";
import { attempt } from "./failures.js";
import { CodeShown, JoinHome, kindOf, Machine, TimeLeft, useAsk, when } from "./homes.js";
import { Icon } from "./icons.js";
import { Row, Shown, Turning } from "./parts.js";
import { Confirm, Part, Trouble } from "./plugin-parts.js";

export const sentWords = (account) => html`We sent a code to <b><${Shown} text=${account.email} /></b>. It works for 10 minutes.`;

/** The email address, and then the code that was sent to it. `isSaid` is for where the page has the words for that already. */
export function SignIn({ account, isSaid }) {
  const [trouble, ask, isBusy] = useAsk(), [text, setText] = useState(""), field = useRef(), hasSent = account.is === "code";
  useLayoutEffect(() => {
    setText("");
    field.current.focus({ preventScroll: true });
  }, [hasSent]);
  // What to type again comes first after trouble.
  useEffect(() => { if (trouble && !isBusy) field.current.focus({ preventScroll: true }); }, [trouble, isBusy]);
  const submit = (event) => {
    event.preventDefault();
    if (!isBusy && text.trim()) ask(hasSent ? enterCode(text.replace(/\D/g, "")) : sendCode(text.trim()));
  };
  const about = { readonly: isBusy, "aria-invalid": trouble ? "true" : null, "aria-describedby": "sign-in-trouble", spellcheck: "false", onInput: (event) => setText(event.target.value) };
  return html`<form class="join-home sign-in" novalidate onSubmit=${submit}>
    ${hasSent && !isSaid && html`<p role="status">${sentWords(account)}</p>`}
    ${hasSent ? html`<label class="entry" key="code">Code from the mail
        <input ref=${field} name="mailCode" value=${text} placeholder="123456" inputmode="numeric" autocomplete="one-time-code" enterkeyhint="go" ...${about} /></label>`
      : html`<label class="entry" key="email">Email address
        <input ref=${field} name="email" type="email" value=${text} placeholder="you@example.com" autocomplete="email" autocapitalize="off" enterkeyhint="go" ...${about} /></label>`}
    <button class="primary" disabled=${isBusy || !text.trim()}>${hasSent ? isBusy ? "Signing in…" : "Sign in" : isBusy ? "Sending…" : "Send code"}</button>
    <div id="sign-in-trouble"><${Trouble} text=${trouble} /></div>
    ${hasSent && html`<p class="sign-in-other">No mail? Look in your spam folder, or <button type="button" class="link" onClick=${() => ask(cancelSignIn())}>start again</button></p>`}
  </form>`;
}

/** What came of asking a home, and the code that it shows. */
function Asked({ homes, name, onAgain }) {
  const { is, isOn } = homes.account.asked, isOpen = is === "waiting" || is === "shown";
  const words = is === "shown" ? html`<b>${name}</b> shows a code now. So does every device that joined it. Enter it here.`
    : is === "declined" ? html`<b>${name}</b> turned this down.`
    : is === "over" ? "That took too long. Ask again to get a new code."
    : isOn ? html`Asking <b>${name}</b> for a code…` : html`<b>${name}</b> can’t be reached now. Turn it on, and it shows a code.`;
  return html`<div class="asked">
    <p role="status">${is === "waiting" && html`<${Turning} />`}<span>${words}</span></p>
    ${isOpen && html`<${JoinHome} homes=${homes} label="Connect" offered=${null} autofocus=${is === "shown"} key=${is} />`}
    <div class="asked-ways">${isOpen ? html`<button class="push" onClick=${() => attempt(cancelAsk())}>Cancel</button>` : html`<button class="push" onClick=${onAgain}>Ask again</button>`}</div>
  </div>`;
}

/** The homes in the account, and a way into those that this device hasn't joined. `more` adds something to each. */
export function AccountHomes({ homes, more = () => null }) {
  const { account, list, here } = homes, { asked } = account, [trouble, ask] = useAsk();
  return html`${account.homes.map(({ id, name, kind, isOn }) => {
      const isHere = id === here?.id, isJoined = isHere || list.some((it) => it.id === id), isAsked = asked?.home === id;
      return html`<div class="account-home" key=${id}>
        <${Machine} name=${name} icon=${kindOf(kind)[1]} isOn=${isOn} about=${isHere ? "This computer" : isJoined ? "This device joined it" : isOn ? "On now" : "Can’t be reached now"}>
          ${!isJoined && !isAsked && html`<button class="push default" aria-label=${`Ask to join ${name}`} onClick=${() => ask(askHome(id))}>Ask to join</button>`}
          ${more({ id, name })}
        </${Machine}>
        ${isAsked && html`<${Asked} homes=${homes} name=${name} onAgain=${() => ask(askHome(id))} />`}
      </div>`;
    })}
    <${Trouble} text=${trouble} />`;
}

/** The account on the Devices page. */
export function AccountPart({ homes }) {
  const { account, list, here } = homes, [isOpen, setOpen] = useState(false), [trouble, ask] = useAsk(), [question, setQuestion] = useState(null);
  const known = [here?.id && { id: here.id, name: "this computer" }, ...list].filter((it) => it && !account.homes?.some(({ id }) => id === it.id));
  if (account.is !== "in") return html`<${Part} icon="user" title="Account">
    ${account.is === "out" && html`<${Row} label="Find your computers by signing in" help="Optional. You can always join with a code instead.">
      ${!isOpen && html`<button class="push" onClick=${() => setOpen(true)}>Sign in</button>`}</${Row}>`}
    ${(isOpen || account.is === "code") && html`<${SignIn} account=${account} />`}
  </${Part}>`;
  return html`<${Part} icon="user" title="Account">
    <${Row} label=${html`<${Shown} text=${account.email} />`} help="A new device finds the computers below once you sign in on it. To join one it still needs a code.">
      <button class="push" onClick=${() => ask(signOut())}>Sign out</button></${Row}>
    <${AccountHomes} homes=${homes} more=${({ id, name }) => html`<button class="tool" aria-label=${`Take ${name} off your account`} title="Take off your account"
      onClick=${() => setQuestion({ title: `Take ${name} off your account?`, label: "Take off", onYes: () => ask(dropHome(id)),
        stops: "New devices don’t find it any more when you sign in on them.", stays: "Devices that joined it stay joined." })}><${Icon} name="trash" size=${12} /></button>`} />
    ${known.map(({ id, name }) => html`<${Row} key=${id} label=${html`Add <${Shown} text=${name} />`} help="So a new device finds it when you sign in."><button class="push" aria-label=${`Add ${name} to your account`} onClick=${() => ask(addHome(id))}>Add</button></${Row}>`)}
    ${account.devices.filter(({ isThis }) => !isThis).map(({ id, name, platform, lastSeen }) => html`<${Machine} key=${id} name=${name} icon=${kindOf(platform)[1]} isOn=${false}
        about=${`Signed in · Last used${when(lastSeen, "at", "on") || " a while ago"}`}>
      <button class="push" aria-label=${`Sign out ${name}`} onClick=${() => ask(endSignIn(id))}>Sign out</button></${Machine}>`)}
    <${Trouble} text=${trouble} />
    <div class="row account-leave"><button class="push danger" onClick=${() => setQuestion({ title: "Delete your account?", label: "Delete", onYes: () => ask(deleteAccount()),
      stops: "Your email address and this list are deleted, and every device is signed out.", stays: "Your bots and chats stay, and so do the devices that joined." })}>Delete account…</button></div>
    ${question && html`<${Confirm} ...${question} onClose=${() => setQuestion(null)} />`}
  </${Part}>`;
}

/** Who wants to join, with the code to enter there. It's always there for screen readers, which only say what changes. */
export function Asks({ homes }) {
  const [trouble, ask] = useAsk(), [blocking, setBlocking] = useState(null), asks = homes?.asks ?? [];
  return html`<div class="asks" role="status">
    ${asks.map(({ id, home, name, platform, code, until }) => {
      const place = homes.list.find((it) => it.id === home)?.name ?? "this computer";
      return html`<div class="ask" key=${id} role="group" aria-label=${`${name} wants to join`}>
        <${Icon} name=${kindOf(platform)[1]} size=${16} />
        <div class="ask-about"><strong><${Shown} text=${`${name} wants to join ${place}`} /></strong>
          <small>If that’s you, enter this code there. Don’t give it to anyone else.</small></div>
        ${code ? html`<${CodeShown} code=${code} />` : html`<span class="ask-waits"><${Turning} />Getting a code…</span>`}
        <div class="ask-ways">${until && html`<${TimeLeft} until=${until} />`}
          <button class="push" onClick=${() => ask(turnDown(id))}>Turn down</button>
          <button class="push" aria-label=${`Block ${name}`} onClick=${() => setBlocking({ id, name })}>Block…</button></div>
      </div>`;
    })}
    <${Trouble} text=${trouble} />
    ${blocking && html`<${Confirm} title=${`Block ${blocking.name}?`} label="Block" onYes=${() => ask(blockAsk(blocking.id))} onClose=${() => setBlocking(null)}
      stops="It can’t ask to join any more." stays="It’s signed in to your account. If you don’t know it, also sign it out under Settings → Devices, and look after your mail." />`}
  </div>`;
}
