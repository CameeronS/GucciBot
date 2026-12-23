// The first start: where the bots live. And what's there while that computer has shown nothing yet.
import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { AccountHomes, Asks, sentWords, SignIn } from "./account.js";
import { otherHome, signOut, switchHome, useHomes } from "./app.js";
import { Portrait } from "./face.js";
import { attempt } from "./failures.js";
import { AwayFix, awayWords, DevicesPage, JoinHome, useAway, useOffered } from "./homes.js";
import { Icon } from "./icons.js";
import { Failed, Shown, Turning, WindowButtons } from "./parts.js";
import { Command } from "./plugin-parts.js";
import { ChooseProvider } from "./providers.js";

/** Installs GucciBot on a server, and ends with a code to join it with. See docs/home-server.md. */
export const serverLine = "curl -fsSL https://github.com/CameeronS/GucciBot/releases/latest/download/install-home.sh | sh";

/** Nobody who has bots, or a home, or devices, is asked where the bots should live. */
export const isFirstStart = (view, homes) => !!homes?.here && homes.current === "this" && !homes.list.length && !homes.here.devices.length
  && view.bots.length === 1 && !view.lines.length && !view.bots[0].rules.length && !view.bots[0].replies.month.user;

const places = [
  { id: "here", icon: "laptop", name: "On this computer", about: "They work while it’s awake" },
  { id: "join", icon: "home", name: "On another computer of mine", about: "See the bots you already have there" },
  { id: "server", icon: "environments", name: "On a server", about: "Always on, even when your computer is off" },
];

/** One step, with the way back to the one before. */
function Step({ title, about, bot, onBack, focuses = true, children }) {
  const heading = useRef();
  useLayoutEffect(() => { if (focuses) heading.current.focus({ preventScroll: true }); }, []);
  return html`<div class="choosing"><div class="place-step">
    ${onBack && html`<${Back} onClick=${onBack} />`}
    ${bot && html`<${Portrait} bot=${bot} size=${72} live />`}
    <h1 tabindex="-1" ref=${heading}>${title}</h1>
    <p>${about}</p>
    ${children}
  </div></div>`;
}

const Back = ({ onClick }) => html`<button type="button" class="step-back" onClick=${onClick}><${Icon} name="chevron" size=${11} />Back</button>`;

/** The choice when there's nothing yet, and after "this computer" the provider as always. */
export function FirstStart({ view, homes, isCovered }) {
  const [place, pick] = useState(isSigning(homes) ? "account" : null), [isBack, setIsBack] = useState(false);
  const back = () => {
    pick(null);
    setIsBack(true);
  };
  useOffered(isCovered ? null : homes, () => pick("join"));
  if (place === "here") return html`<${ChooseProvider} providers=${view.agents.providers} before=${html`<${Back} onClick=${back} />`} />`;
  if (place === "account" && homes.account) return html`<${AccountStep} homes=${homes} onBack=${back} />`;
  if (place === "join") return html`<${JoinStep} key="join" homes=${homes} onBack=${back} />`;
  if (place === "server") return html`<${Step} key="server" title="Set up your server" about="GucciBot keeps running there, and this computer shows your bots." onBack=${back}>
    <ol class="place-todo">
      <li><strong>Paste this line on the server</strong><${Command} text=${serverLine} /><small>For Linux, such as Ubuntu 22.04 or later. It needs no sudo, and keeps GucciBot on after a restart.</small></li>
      <li><strong>Enter the code it shows</strong><${JoinHome} homes=${homes} label="Connect" /></li>
    </ol>
  </${Step}>`;
  return html`<${Step} key="where" title="Where should your bots live?" about="Your bots and chats stay there. All your devices connect to it." bot=${view.bots[0]} focuses=${isBack}>
    <div class="places">
      ${places.map(({ id, icon, name, about }) => html`<button key=${id} type="button" class="option" onClick=${() => pick(id)}>
        <i><${Icon} name=${icon} size=${18} /></i><span><strong>${name}</strong><small>${about}</small></span><${Icon} name="chevron" size=${12} />
      </button>`)}
    </div>
    <${ToAccount} homes=${homes} onClick=${() => pick("account")} />
  </${Step}>`;
}

/** Someone who began to sign in, or did, goes on there. */
const isSigning = (homes) => ["code", "in"].includes(homes?.account?.is);

const ToAccount = ({ homes, onClick }) => homes.account && html`<p class="to-account">${homes.account.is === "in" ? html`You’re signed in. <button type="button" class="link" onClick=${onClick}>Show your computers</button>`
  : html`Have an account? <button type="button" class="link" onClick=${onClick}>Sign in</button>`}</p>`;

/** Signing in, and then the homes to choose from. */
function AccountStep({ homes, onBack }) {
  const { account } = homes;
  const hasSent = account.is === "code";
  if (account.is !== "in") return html`<${Step} key="sign-in" title=${hasSent ? "Check your mail" : "Sign in"} focuses=${false} onBack=${onBack}
      about=${hasSent ? sentWords(account) : "We mail you a code. Then you see the computers your bots live on."}>
    <${SignIn} account=${account} isSaid /></${Step}>`;
  return html`<${Step} key="account" title=${account.homes.length ? "Your computers" : "No computers yet"} onBack=${onBack}
      about=${account.homes.length ? "Ask one to join it. It then shows a code to enter here." : html`On the computer your bots live on, open <b>Settings → Devices</b>, sign in under <b>Account</b> and add it.`}>
    ${account.homes.length > 0 && html`<div class="settings-card account-homes"><${AccountHomes} homes=${homes} /></div>`}
    <p class="to-account"><${Shown} text=${account.email} /> <button type="button" class="link" onClick=${() => attempt(signOut())}>Sign out</button></p>
  </${Step}>`;
}

const JoinStep = ({ homes, onBack, children }) => html`<${Step} title="Connect to your bots" focuses=${!!homes.offered} onBack=${onBack}
    about=${html`On the computer they live on, open <b>Settings → Devices</b> in GucciBot and choose <b>Add a device</b>. It shows a code to enter here.`}>
  <${JoinHome} homes=${homes} label="Connect" autofocus />
  ${children}
</${Step}>`;

/** The window while there's nothing to show from the home in use, or on a phone that has none yet. */
export function NoHome() {
  const homes = useHomes(), away = useAway(homes), [isManaging, setManaging] = useState(false), [wantsAccount, setWantsAccount] = useState(null);
  const home = otherHome(homes), words = home && awayWords(away?.isShown ? away : { ...home, standing: { is: "connecting" } });
  const isRefused = away?.standing.is === "refused", devices = () => setManaging(true);
  useOffered(homes, () => home ? devices() : setWantsAccount(false));
  return html`<div class="window">
    <header data-tauri-drag-region><div class="creation-title" data-tauri-drag-region>GucciBot</div><div class="call" data-tauri-drag-region /><${WindowButtons} /></header>
    <main>
      <div class="conversation" inert=${isManaging}><${Asks} homes=${homes} />${home ? html`<div class="choosing"><div class="reaching">
          <span class="reaching-mark">${isRefused ? html`<${Icon} name="warning" size=${26} />` : html`<${Turning} />`}</span>
          <div role="status"><h1><${Shown} text=${words.title} /></h1><p>${words.about && html`<${Shown} text=${words.about} />`}</p></div>
          <div class="reaching-ways">
            ${away && html`<${AwayFix} away=${away} onDevices=${devices} kind="large default" />`}
            ${homes.here && html`<button class="push large" onClick=${() => attempt(switchHome("this"))}>Use the bots on this computer</button>`}
            <button class="push large" onClick=${devices}>Devices</button>
          </div>
        </div></div>` : homes && (homes.account && (wantsAccount ?? isSigning(homes)) ? html`<${AccountStep} homes=${homes} onBack=${() => setWantsAccount(false)} />`
          : html`<${JoinStep} homes=${homes}><${ToAccount} homes=${homes} onClick=${() => setWantsAccount(true)} /></${JoinStep}>`)}<${Failed} isLast /></div>
      ${isManaging && html`<aside class="app-settings settings plugins" aria-label="Devices"><${DevicesPage} homes=${homes} onClose=${() => setManaging(false)} /></aside>`}
    </main>
  </div>`;
}
