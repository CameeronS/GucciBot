// Gmail and Outlook: connecting them, which bots may use them, and whose new mail the user wants to hear about.
import { html, useRef, useState } from "./preact.js";
import { act, openLink, pickGmailClient, tryAct, usePlace } from "./app.js";
import { Icon } from "./icons.js";
import { Row, Shown, useSend } from "./parts.js";
import { againThere, BotAccess, Disconnect, Onboarding, OnlyThere, Options, Part, Todo, Trouble, useHalfway, useSignIn, Values, Waits } from "./plugin-parts.js";
import { store } from "./vault.js";

/** Where our own guide says more about registering an app at Microsoft. */
const outlookGuide = "https://github.com/CameeronS/GucciBot/blob/main/docs/outlook.md";
const google = "https://console.cloud.google.com";

const accesses = [
  { id: "read", name: "Read mail and calendar", about: "Bots look things up. Nothing is sent or added." },
  { id: "write", name: "Read, and send or add when I click", about: "Bots can also write emails and events. Each one waits for your click." },
];

const allKinds = { important: "Important", primary: "Primary", updates: "Updates", promotions: "Promotions", social: "Social", forums: "Forums" };

const services = {
  gmail: { name: "Gmail", by: "Google", kinds: allKinds, tries: "What did Anna write about Friday?",
    reads: "Bots never see your mail. Claude Code reads it without any tools, and only you see the answer. Nothing is sent until you click\u00a0Send." },
  outlook: { name: "Outlook", by: "Microsoft", kinds: { important: "Important", primary: "Focused inbox" }, tries: "What’s on my calendar on Friday?",
    reads: "Bots never see your mail or calendar. Claude Code reads them without any tools, and only you see the answer." },
};

const about = {
  gmail: "Find things in your mail, and write emails that go out when you click.",
  outlook: "Find things in your mail and calendar, and add events when you click.",
};

const mailOf = (view, id) => view.mail?.[id];
const signingIn = (id, home) => `Finish signing in with ${services[id].by} ${home ? `on ${home}` : "in your browser"}.`;
const giveUp = (service) => act("cancelMail", { service });

/** A plugin for one of the two services. */
const mailPlugin = (id, Setup) => ({
  id, name: services[id].name, about: about[id],
  isThere: ({ view }) => !!mailOf(view, id),
  status({ view, home }) {
    const { account, email, isSetUp } = mailOf(view, id), onlyThere = `connect ${services[id].name}`;
    if (account.is === "connecting") return { is: "connecting", what: signingIn(id, home) };
    if (account.is === "connected") return { is: "connected", what: account.what };
    if (account.is === "off") return { is: "off", onlyThere };
    // Without an address nobody was signed in yet, so it's the first try that went wrong.
    const again = { label: email ? "Reconnect" : "Try again" };
    return { is: "broken", what: account.what, hasMore: true, onlyThere, main: isSetUp ? { ...again, run: () => tryAct("reconnectMail", { service: id }) } : { ...again, setup: {} } };
  },
  cancel: () => giveUp(id),
  forBot({ view }, bot) {
    const { account, email, withheld } = mailOf(view, id), isBroken = account.is === "broken";
    if (account.is === "off" || !email && !isBroken) return { value: "Not connected" };
    return withheld.includes(bot.id) ? { value: "Not allowed" } : isBroken ? { value: "Needs a look" } : { value: "Allowed", isOn: true };
  },
  Setup,
  Manage: ({ app, onSetup }) => html`<${ManageMail} id=${id} home=${app.home} mail=${mailOf(app.view, id)} bots=${app.view.bots} onSetup=${onSetup} />`,
});

const kept = (place, what) => `The sign-in stays ${place === "this computer" ? `in ${store} ` : ""}on ${place}.${what ? ` ${what}` : ""}`;

/** What's the same at the end of both. */
const connected = (id, { account, withheld }, onManage) => ({
  heading: `${services[id].name} is connected`,
  about: html`You’re signed in as <strong class="selectable"><${Shown} text=${account.what} /></strong>. ${withheld.length ? "The bots you allowed" : "All your bots"} can use\u00a0it.`,
  tries: services[id].tries,
  more: html`<button type="button" class="push large" onClick=${onManage}>Manage</button>`,
});

function SetupGmail({ app, onClose, onManage }) {
  const { account, isSetUp } = mailOf(app.view, "gmail"), signIn = useSignIn(account);
  const [{ at, wantsOther }, keep] = useHalfway("gmail", { at: 0, wantsOther: false }, signIn.isDone), go = (at) => keep({ at });
  const [isChoosing, setChoosing] = useState(false), place = usePlace();
  const choose = async () => {
    setChoosing(true);
    try {
      await signIn.start(pickGmailClient, true);
    } finally {
      setChoosing(false);
    }
  };
  const unverified = html`Google warns that it hasn’t verified the app, because it’s your own. Choose <b>Advanced</b>, go on to it, and allow both reading and sending.`;
  const signingIn = { heading: "Sign in with Google", next: "Sign in", trouble: signIn.trouble, run: () => signIn.start(() => tryAct("reconnectMail", { service: "gmail" })),
    body: html`<p>GucciBot still knows your Google client, so there’s nothing to set up. ${kept(place)}</p><p>${unverified}</p>`,
    more: html`<button type="button" class="link" onClick=${() => keep({ wantsOther: true, at: 4 })}>Use another client file</button>` };
  const file = { heading: "Choose the file you downloaded", next: isChoosing ? "Choosing…" : "Choose file…", isBusy: isChoosing, run: choose, trouble: signIn.trouble,
    body: html`<p>It’s called something like <b>client_secret_….json</b>. Your browser opens after that. GucciBot doesn’t need the file again. ${kept(place)}</p><p>${unverified}</p>` };
  const steps = isSetUp && !wantsOther ? [signingIn] : [
    { heading: "Make a Google project", open: { label: "Open Google Cloud", address: `${google}/projectcreate` },
      body: html`<p>Gmail only lets in apps that are registered with Google. Yours is free and only for you.</p>`, then: html`<${Todo} items=${["Enter any name, such as GucciBot.", html`Choose <b>Create</b>.`]} />`,
      more: html`<button type="button" class="link" onClick=${() => go(5)}>I have the client file</button>` },
    { heading: "Turn on the Gmail API", open: { label: "Open Gmail API", address: `${google}/apis/library/gmail.googleapis.com` },
      then: html`<${Todo} items=${["Check that your new project is picked at the top.", html`Choose <b>Enable</b>.`]} />` },
    { heading: "Fill in the sign-in page", open: { label: "Open Google Auth Platform", address: `${google}/auth/overview` },
      then: html`<${Todo} items=${[html`Choose <b>Get started</b>.`, "Enter a name and your email address.", html`Pick <b>External</b> as the audience, and finish.`]} />` },
    { heading: "Publish it", open: { label: "Open Audience", address: `${google}/auth/audience` },
      then: html`<${Todo} items=${[html`Choose <b>Publish app</b>.`, html`Check that it now says <b>In production</b>.`]} /><p>In <b>Testing</b>, Google signs you out after seven days.</p>` },
    { heading: "Create a client", open: { label: "Open Clients", address: `${google}/auth/clients/create` },
      then: html`<${Todo} items=${[html`Pick <b>Desktop app</b> as the application type.`, html`Choose <b>Create</b>, then <b>Download JSON</b>.`]} /><p>Keep that file to yourself.</p>` },
    file,
  ];
  return html`<${Onboarding} id="gmail" title="Connect Gmail" browser steps=${steps} at=${Math.min(at, steps.length - 1)} go=${go} onClose=${onClose}
    waiting=${signIn.isWaiting && { about: unverified, onCancel: () => giveUp("gmail") }}
    done=${signIn.isDone && connected("gmail", app.view.mail.gmail, onManage)} />`;
}

const isId = (text) => /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(text);
const looksWrong = (text) => !!text && !isId(text) && (text.length >= 36 || /[^0-9a-f-]/i.test(text));

function SetupOutlook({ app, onClose, onManage }) {
  const { account, isSetUp, access: before } = mailOf(app.view, "outlook"), signIn = useSignIn(account);
  const [so, keep] = useHalfway("outlook", { at: 0, wantsOther: false, client: "", access: before ?? "read" }, signIn.isDone), { at, access } = so, go = (at) => keep({ at });
  const [client, setClient] = useState(so.client), id = client.trim(), isWrong = looksWrong(id), knows = isSetUp && !so.wantsOther, place = usePlace();
  // What isn't an ID could be the app's secret, which isn't kept.
  const type = (text) => {
    setClient(text);
    keep({ client: looksWrong(text.trim()) ? "" : text });
  };
  const last = { heading: "What may bots do?", next: "Sign in with Microsoft", trouble: signIn.trouble,
    run: () => signIn.start(() => tryAct("connectOutlook", { client: knows ? null : id, access })),
    body: html`<${Options} label="What bots may do" options=${accesses} value=${access} onChange=${(access) => keep({ access })} /><p>${kept(place, "You can change this later.")}</p>`,
    more: knows && html`<button type="button" class="link" onClick=${() => keep({ wantsOther: true, at: 0 })}>Use another app</button>` };
  const steps = knows ? [last] : [
    { heading: "Register an app at Microsoft", open: { label: "Open Microsoft Entra", address: "https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/CreateApplicationBlade/quickStartType~/null/isMSAApp~/false" },
      body: html`<p>Outlook only lets in apps that are registered with Microsoft. Yours is free and only for you.</p>`,
      then: html`<p>Fill in the form like this, then choose <b>Register</b>.</p>
        <${Values} values=${[
          ["Name", "GucciBot", true],
          ["Supported account types", "Any Entra ID Tenant + Personal Microsoft accounts"],
          ["Redirect URI, platform", "Public client/native (mobile & desktop)"],
          ["Redirect URI, address", "http://localhost", true],
        ]} />
        <p>Microsoft may ask you to make a free Azure account first. <button type="button" class="link" onClick=${() => openLink(outlookGuide)}>Read more in the guide</button></p>`,
      more: html`<button type="button" class="link" onClick=${() => go(1)}>I have an app</button>` },
    { heading: "Paste its ID", isReady: isId(id),
      body: html`<p>Copy the <b>Application (client) ID</b> from the page of your new app. It isn’t a secret.</p>
        <label class="entry">Application (client) ID
          <input name="client" value=${client} spellcheck="false" autocapitalize="off" autocomplete="off" aria-invalid=${isWrong ? "true" : null} aria-describedby="client-check"
            placeholder="1b2c3d4e-5f60-7a8b-9c0d-1e2f3a4b5c6d" onInput=${(event) => type(event.target.value)} />
        </label>
        <p id="client-check" class="onboard-check" data-is=${isId(id) ? "right" : isWrong ? "wrong" : null} role="status">${isId(id) ? html`<${Icon} name="check" size=${11} line=${2.4} />That’s an ID`
          : isWrong ? "That isn’t an ID. It has 36 characters: digits, dashes and the letters a to f." : "It has 36 characters, with dashes in it."}</p>` },
    last,
  ];
  return html`<${Onboarding} id="outlook" title="Connect Outlook" browser steps=${steps} at=${Math.min(at, steps.length - 1)} go=${go} onClose=${onClose}
    waiting=${signIn.isWaiting && { about: "Pick your Microsoft account and choose Accept. Come back here after that.", onCancel: () => giveUp("outlook") }}
    done=${signIn.isDone && connected("outlook", app.view.mail.outlook, onManage)} />`;
}

function ManageMail({ id, home, mail, bots, onSetup }) {
  const { name, reads } = services[id], { account, email, access, isSetUp } = mail;
  const isOn = account.is === "connected", isWaiting = account.is === "connecting";
  return html`
    <${Part} icon="user" title="Account">
      <${Row} label=${isOn ? "Connected as" : account.is === "broken" && email ? "Signed in before as" : "Account"}>
        ${isOn ? html`<span class="connected selectable"><${Icon} name="done" size=${13} /><${Shown} text=${account.what} /></span>`
          : account.is === "off" ? html`<button class="push default" disabled=${!!home} onClick=${() => onSetup()}>Connect…</button>`
          : html`<span class="value selectable">${email ? html`<${Shown} text=${email} />` : "Not connected"}</span>`}
      </${Row}>
      ${isWaiting && html`<${Waits} text=${signingIn(id, home)} onCancel=${() => giveUp(id)} />`}
      ${account.is === "broken" && html`<${Trouble} text=${account.what}>
        <button class="push" disabled=${!!home} onClick=${() => isSetUp ? act("reconnectMail", { service: id }) : onSetup()}>${email ? "Reconnect" : "Try again"}</button></${Trouble}>`}
      ${home && ["off", "broken"].includes(account.is) && html`<${OnlyThere} home=${home} what=${`connect ${name}`} />`}
      ${account.is === "off" && html`<div class="row about">${about[id]}</div>`}
      ${account.is !== "off" && html`<div class="row about">${reads}</div>`}
    </${Part}>
    ${id === "outlook" && account.is !== "off" && html`<${Part} icon="shield" title="What bots may do">
      <${Options} label="What bots may do" options=${accesses.map((it) => ({ ...it, isOff: !!home && it.id === "write" && access === "read" }))} value=${access} disabled=${isWaiting} onChange=${(access) => act("chooseMailAccess", { service: id, access })} />
      ${access === "read" && home ? html`<${OnlyThere} home=${home} what="let bots send or add" />` : access === "read" && html`<div class="row about">To let bots send or add, Microsoft asks you once more in your browser.</div>`}
    </${Part}>`}
    ${account.is !== "off" && html`
      <${BotAccess} bots=${bots} withheld=${mail.withheld} onChange=${(bot, on) => act("letBotUseMail", { service: id, bot, on })} />
      <${Watches} id=${id} watches=${mail.watches} />
      <${Disconnect} name=${name} onYes=${() => act("disconnectMail", { service: id })}
        stops=${`Bots can’t look in ${name} any more. Answers, new mail and drafts from it go away here.`}
        stays=${`${id === "outlook" ? "Your mail and calendar stay as they are" : "Your mail stays as it is"}. GucciBot remembers who you watch and which bots may use it.${id === "gmail" ? " To connect again, you need your client file from Google." : ""}${home ? ` ${againThere(home)}` : ""}`} />`}`;
}

/** An address, or a domain for everyone there. The same as Rust takes. */
function isSender(text) {
  const typed = text.trim().replace(/^@+/, "");
  return typed.length <= 254 && /^(?=[a-z\d])([a-z\d.+_-]+@)?[a-z\d+_][a-z\d+_-]*(\.[a-z\d+_][a-z\d+_-]*)+$/i.test(typed);
}

/** Whose new mail the user wants to hear about. */
function Watches({ id, watches }) {
  const [sender, setSender] = useState(""), [isWrong, setWrong] = useState(false), field = useRef(), send = useSend(), { kinds } = services[id];
  const senders = watches.filter((it) => it.from), other = Object.keys(kinds).filter((kind) => !watches.includes(kind));
  const add = (event) => {
    event.preventDefault();
    if (!sender.trim()) return;
    if (!isSender(sender)) {
      setWrong(true);
      return field.current.focus({ preventScroll: true });
    }
    send(() => act("watchMail", { service: id, what: { from: sender } }), () => setSender(""));
  };
  const watched = (what, name) => html`<div class="row" key=${name}><span class="selectable">${name}</span>
    <button class="tool" aria-label=${`Stop watching ${name}`} title="Remove" onClick=${() => act("unwatchMail", { service: id, what })}><${Icon} name="cross" size=${11} /></button></div>`;
  return html`<${Part} icon="bell" title="New mail">
    <form class="row" onSubmit=${add}><span>Tell me about new mail from</span>
      <input ref=${field} name="sender" value=${sender} placeholder="anna@example.com" aria-label="Address or domain" aria-invalid=${isWrong ? "true" : null} aria-describedby=${isWrong ? "sender-check" : null}
        maxlength="254" autocomplete="off" spellcheck="false" autocapitalize="off" onInput=${(event) => { setSender(event.target.value); setWrong(false); }} />
      <button class="push" disabled=${!sender.trim()}>Add</button>
      ${isWrong && html`<p id="sender-check" class="watch-check" role="alert">Type a whole address, such as anna@example.com, or a domain for everyone there, such as example.com.</p>`}
    </form>
    ${senders.map((it) => watched(it, it.from))}
    ${watches.filter((it) => kinds[it]).map((it) => watched(it, kinds[it]))}
    ${other.length > 0 && html`<label class="row"><span>Or a kind of mail</span>
      <span class="choice"><span>Choose…</span><i><${Icon} name="updown" size=${9.5} /></i>
        <select aria-label="Kind of mail" value="" onChange=${(event) => { act("watchMail", { service: id, what: event.target.value }); event.target.value = ""; }}>
          <option value="" disabled>Choose…</option>${other.map((kind) => html`<option value=${kind}>${kinds[kind]}</option>`)}
        </select>
      </span></label>`}
    <div class="row about">GucciBot looks every few minutes while it runs, and only for what you add here.</div>
  </${Part}>`;
}

export const gmail = mailPlugin("gmail", SetupGmail);
export const outlook = mailPlugin("outlook", SetupOutlook);
