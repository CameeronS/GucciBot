// T3 Code: the sign-in for its threads.
import { html, useEffect } from "./preact.js";
import { act, tryAct } from "./app.js";
import { Icon } from "./icons.js";
import { isDirect, Row } from "./parts.js";
import { againThere, Command, Disconnect, Onboarding, OnlyThere, Part, Todo, Trouble, useSignIn, Waits } from "./plugin-parts.js";

const codeCommand = "t3 auth pairing create --ttl 5m";
const inBrowser = "Finish in your browser. Paste a sign-in code there and pick Full access.";
const account = ({ isConnected, isConnecting, connectionProblem: what }) =>
  isConnecting ? { is: "connecting" } : isConnected ? { is: "connected" } : what ? { is: "broken", what } : { is: "off" };
const thereNow = (home) => `Someone is connecting this on ${home}.`;
const notYet = "You can connect once GucciBot has started.";

/** What the user gets for it. Bots that run in T3 Code start threads without it too. */
const why = (view) => isDirect(view) || view.agents?.isUndecided ? "Optional. Connect so your bots can start, follow and answer threads."
  : "Connect for image attachments, faster replies and threads on your other computers.";

function status({ view, home }) {
  const { is, what } = account(view), onlyThere = "connect T3 Code";
  if (is === "connecting") return { is, what: home ? thereNow(home) : inBrowser };
  if (is === "broken") return { is, what, hasMore: true, onlyThere, main: { label: "Reconnect", setup: { begins: true } } };
  if (is === "off") return { is, what: view.isUsable ? "" : notYet, hasMore: true, onlyThere };
  return { is, what: home ?? "This computer" };
}

const setupHelp = html`<p>GucciBot needs <b>Full access</b> to write in its own threads. The approval lasts 30 days. You can end it in T3 Code under <b>Settings → Sharing &\u00a0access</b>.</p>`;

function Setup({ app, options, onClose, onManage }) {
  const { view } = app, signIn = useSignIn(account(view));
  const connect = () => signIn.start(() => tryAct("connect"));
  useEffect(() => { if (options.begins) connect(); }, []);
  const steps = [{
    heading: "Get a sign-in code", next: signIn.trouble ? "Try again" : "Open T3 Code", isReady: view.isUsable, run: connect, trouble: signIn.trouble,
    body: html`<p>${why(view)}</p><p>Run this in a terminal. The code it gives you works for five minutes.</p><${Command} text=${codeCommand} />${setupHelp}${!view.isUsable && html`<p role="status">${notYet}</p>`}`,
  }];
  return html`<${Onboarding} id="t3code" title="Connect T3 Code" browser steps=${steps} at=${0} onClose=${onClose}
    waiting=${signIn.isWaiting && { about: "T3 Code asks there whether GucciBot may connect.", onCancel: () => act("cancelConnect"),
      body: html`<${Todo} items=${["Paste the code from your terminal.", html`Pick <b>Full access</b> and approve it.`]} /><${Command} text=${codeCommand} />` }}
    done=${signIn.isDone && { heading: "T3 Code is connected", about: "Your bots can start, follow and answer its threads.", tries: "Start a thread that fixes the login tests.",
      more: html`<button type="button" class="push large" onClick=${onManage}>Manage</button>` }} />`;
}

function Manage({ app, onSetup }) {
  const { view } = app, { is } = account(view);
  return html`
    <${Part} icon="threads" title="Threads">
      <${Row} label="T3 Code">${is === "connected" ? html`<span class="connected"><${Icon} name="done" size=${13} />Connected</span>`
        : is === "off" ? html`<button class="push default" disabled=${!!app.home || !view.isUsable} onClick=${() => onSetup()}>Connect…</button>` : html`<span class="value">Not connected</span>`}</${Row}>
      ${is === "connecting" && html`<${Waits} text=${app.home ? thereNow(app.home) : inBrowser} onCancel=${() => act("cancelConnect")} />`}
      ${is !== "connecting" && html`<${Trouble} text=${view.connectionProblem}>${is === "broken" && html`<button class="push" disabled=${!!app.home} onClick=${() => onSetup({ begins: true })}>Reconnect</button>`}</${Trouble}>`}
      ${app.home && ["off", "broken"].includes(is) && html`<${OnlyThere} home=${app.home} what="connect T3 Code" />`}
      ${is === "off" && !view.isUsable && html`<div class="row about" role="status">${notYet}</div>`}
      <div class="row about">${is === "connected" ? "Your bots can start, follow and answer threads." : why(view)}</div>
    </${Part}>
    ${is === "connected" && html`<${Disconnect} name="T3 Code" onYes=${() => act("disconnectT3")}
      stops=${isDirect(view) ? "Your bots can’t start, follow or answer threads any more." : "Replies get slower, and images and threads on other computers stop working."}
      stays=${`Your threads and bots stay.${app.home ? ` ${againThere(app.home)}` : ""}`} />`}`;
}

export const t3code = {
  id: "t3code", name: "T3 Code", about: "Start, follow and answer coding threads, also on your other computers.",
  isThere: () => true, isOff: ({ view }) => !view.isUsable, offer: ({ view }) => why(view),
  status, Setup, Manage, cancel: () => act("cancelConnect"),
};
