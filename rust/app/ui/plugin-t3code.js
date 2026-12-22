// T3 Code: the sign-in for its threads, and the user's other computers, where bots can live too.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, linkEnvironment, openLink } from "./app.js";
import { Icon } from "./icons.js";
import { Dialog, Glide, isDirect, Row, runners, Shown } from "./parts.js";
import { Command, Confirm, CopyButton, Disconnect, Onboarding, Part, Tile, Todo, Trouble, useSignIn } from "./plugin-parts.js";
import { Waits } from "./plugin-mail.js";

const codeCommand = "t3 auth pairing create --ttl 5m";
/** How to set up the server for pairing codes and what runs on the other computer. */
const guide = "https://github.com/CameeronS/GucciBot/blob/main/docs/connecting-devices.md";
const inBrowser = "Finish in your browser. Paste a sign-in code there and pick Full access.";
const account = ({ isConnected, isConnecting, connectionProblem: what }) =>
  isConnecting ? { is: "connecting" } : isConnected ? { is: "connected" } : what ? { is: "broken", what } : { is: "off" };
const computers = (count) => (count === 1 ? "1 linked computer" : `${count} linked computers`);
const named = (names) => names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;

/** What the user gets for it. Bots that run in T3 Code start threads without it too. */
const why = (view) => isDirect(view) || view.agents?.isUndecided ? "Optional. Connect so your bots can start, follow and answer threads."
  : "Connect for image attachments, faster replies and threads on your other computers.";

function status({ view }) {
  const { is, what } = account(view), linked = view.environments ?? [], away = linked.filter((it) => !it.online).length;
  const refused = linked.find((it) => it.trouble === "refused");
  if (is === "connecting") return { is, what: inBrowser };
  if (is === "broken") return { is, what, hasMore: true, main: { label: "Reconnect", setup: { begins: true } } };
  if (refused) return { is: "broken", what: `${refused.name} doesn’t accept this link any more. Link it again.`, main: { label: "Manage", manages: true } };
  if (is === "off") return { is, what: linked.length ? computers(linked.length) : "", hasMore: true };
  return { is, what: ["This computer", linked.length && computers(linked.length), away && (away === linked.length ? "can’t be reached" : `${away} can’t be reached`)].filter(Boolean).join(" · ") };
}

const setupHelp = html`<p>GucciBot needs <b>Full access</b> to write in its own threads. The approval lasts 30 days. You can end it in T3 Code under <b>Settings → Sharing &\u00a0access</b>.</p>`;

function Setup({ app, options, onClose, onManage }) {
  const { view } = app, signIn = useSignIn(account(view));
  const connect = () => signIn.start(() => act("connect"));
  useEffect(() => { if (options.begins) connect(); }, []);
  const steps = [{
    heading: "Get a sign-in code", next: signIn.trouble ? "Try again" : "Open T3 Code", isReady: view.isUsable, run: connect, trouble: signIn.trouble,
    body: html`<p>${why(view)}</p><p>Run this in a terminal. The code it gives you works for five minutes.</p><${Command} text=${codeCommand} />${setupHelp}`,
  }];
  return html`<${Onboarding} id="t3code" title="Connect T3 Code" browser steps=${steps} at=${0} onClose=${onClose}
    waiting=${signIn.isWaiting && { about: "T3 Code asks there whether GucciBot may connect.", onCancel: () => act("cancelConnect"),
      body: html`<${Todo} items=${["Paste the code from your terminal.", html`Pick <b>Full access</b> and approve it.`]} /><${Command} text=${codeCommand} />` }}
    done=${signIn.isDone && { heading: "T3 Code is connected", about: "Your bots can start, follow and answer its threads.", tries: "Start a thread that fixes the login tests.",
      more: html`<button type="button" class="push large" onClick=${onManage}>Manage</button>` }} />`;
}

function Manage({ app, onSetup }) {
  const { view } = app, { is, what } = account(view), [linking, setLinking] = useState(null), linked = view.environments ?? [];
  const server = useRef();
  /** A code goes through the Connect server, so that comes first. */
  const pair = () => {
    if (view.connectUrl) return act("createPairingCode");
    server.current.open = true;
    server.current.querySelector("input").focus();
  };
  return html`
    <${Part} icon="threads" title="Threads">
      <${Row} label="T3 Code">${is === "connected" ? html`<span class="connected"><${Icon} name="done" size=${13} />Connected</span>`
        : is === "off" ? html`<button class="push default" disabled=${!view.isUsable} onClick=${() => onSetup()}>Connect…</button>` : html`<span class="value">Not connected</span>`}</${Row}>
      ${is === "connecting" && html`<${Waits} text=${inBrowser} onCancel=${() => act("cancelConnect")} />`}
      ${is === "broken" && html`<${Trouble} text=${what}><button class="push" onClick=${() => onSetup({ begins: true })}>Reconnect</button></${Trouble}>`}
      <div class="row about">${is === "connected" ? "Your bots can start, follow and answer threads." : why(view)}</div>
    </${Part}>
    <${Part} icon="environments" title="Computers" class="environments">
      <${Machine} icon="laptop" name="This computer" isOnline about=${html`<small>Bots live here unless you give them another home.</small>`} />
      ${linked.map((it) => html`<${Linked} key=${it.id} computer=${it} bots=${view.bots.filter((bot) => bot.home === it.id)} onLink=${() => setLinking(it)} />`)}
      <div class="row about">After linking a computer, pick it in Bot settings → Bot Profile → Home environment to have a bot live there.</div>
      <div class="row env-actions">
        <button class="push" onClick=${() => setLinking({})}><${Icon} name="link" size=${11} />Link a computer…</button>
        <button class="push" onClick=${pair}><${Icon} name="key" size=${11} />Pair this computer</button>
      </div>
      ${view.pairing && html`<${Pairing} key=${view.pairing.code} pairing=${view.pairing} />`}
      <${Server} place=${server} address=${view.connectUrl ?? ""} />
    </${Part}>
    ${is === "connected" && html`<${Disconnect} name="T3 Code" onYes=${() => act("disconnectT3")}
      stops=${isDirect(view) ? "Your bots can’t start, follow or answer threads any more." : "Replies get slower, and images and threads on other computers stop working."}
      stays="Your threads, bots and linked computers stay." />`}
    ${linking && html`<${LinkComputer} again=${linking} address=${view.connectUrl ?? ""} onClose=${() => setLinking(null)} />`}`;
}

const Machine = ({ icon, name, isOnline, about, children }) => html`<div class="row env-row" role="group" aria-label=${name}>
  <span class="env-icon" data-online=${isOnline ? "" : null} aria-hidden="true"><${Icon} name=${icon} size=${14} /></span>
  <div class="env-meta"><span class="env-name"><${Shown} text=${name} /></span>${about}</div>
  ${children}
</div>`;

const troubles = { unreachable: "Can’t be reached. It may be asleep or offline.", refused: "Doesn’t accept this link any more. Get a new code there and link it again." };

function Linked({ computer, bots, onLink }) {
  const { id, name, online, trouble, latencyMs, runners: found = [] } = computer;
  const [isAsking, setAsking] = useState(false), [isTrying, setTrying] = useState(false), latest = JSON.stringify(computer);
  // The answer is a change to this computer, or nothing when it's still the same.
  useEffect(() => {
    if (!isTrying) return;
    const wait = setTimeout(() => setTrying(false), 6000);
    return () => clearTimeout(wait);
  }, [isTrying]);
  const seen = useRef(latest);
  useEffect(() => {
    if (seen.current !== latest) setTrying(false);
    seen.current = latest;
  }, [latest]);
  const retry = () => {
    setTrying(true);
    act("retryEnvironment", { id });
  };
  const what = trouble ?? (online ? null : "unreachable"), lives = named(bots.map((bot) => bot.name));
  return html`
    <${Machine} icon="monitor" name=${name} isOnline=${online && !what} about=${what
      ? html`<small class="env-trouble" role="status">${isTrying ? "Trying again…" : troubles[what]}</small>`
      : html`<small class="env-runners">${latencyMs != null && html`<span class="env-state online">${latencyMs} ms</span>`}${found.map((it) => html`<span key=${it}>${runners[it] ?? it}</span>`)}</small>`}>
      ${what === "refused" ? html`<button class="push" onClick=${onLink}>Link again…</button>`
        : what && html`<button class="push" disabled=${isTrying} onClick=${retry}>Try again</button>`}
      <button class="tool" aria-label=${`Unlink ${name}`} title="Unlink" onClick=${() => setAsking(true)}><${Icon} name="trash" size=${12} /></button>
    </${Machine}>
    ${isAsking && html`<${Confirm} title=${`Unlink ${name}?`} label="Unlink" onYes=${() => act("unlinkEnvironment", { id })} onClose=${() => setAsking(false)}
      stops=${bots.length ? `${lives} ${bots.length === 1 ? "lives" : "live"} there and ${bots.length === 1 ? "moves" : "move"} back to this computer.` : "No bot lives there. This computer stops talking to it."}
      stays="What’s on the other computer stays there. You can link it again later." />`}`;
}

function Pairing({ pairing }) {
  const until = pairing.expiresAt * 1000, [left, setLeft] = useState(until - Date.now());
  useEffect(() => {
    const timer = setInterval(() => setLeft(until - Date.now()), 1000);
    return () => clearInterval(timer);
  }, [until]);
  const isOver = left <= 0, minutes = Math.ceil(left / 60000);
  return html`<div class="env-pair-card" role="status">
    <div class="env-pair-info">
      <span>${isOver ? "This code has run out" : "Type this on the other computer"}</span>
      <code class="env-pair-code selectable" data-over=${isOver ? "" : null}>${pairing.code}</code>
      <small>${isOver ? "Get a new one to go on." : `Works once, for ${minutes === 1 ? "another minute" : `${minutes} more minutes`}, until ${new Date(until).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}`}</small>
    </div>
    <div class="env-pair-buttons">
      ${isOver ? html`<button class="push" onClick=${() => act("createPairingCode")}>New code</button>` : html`<${CopyButton} text=${pairing.code} label="the pairing code" />`}
      <button class="link" onClick=${() => act("dismissPairingCode")}>Dismiss</button>
    </div>
  </div>`;
}

const tidy = (address) => address.trim().replace(/\/+$/, "");

/** Few people change this, so it's folded away until it's needed. */
function Server({ place, address }) {
  const [text, setText] = useState(address);
  useEffect(() => setText(address), [address]);
  const save = (event) => {
    event.preventDefault();
    act("setConnectUrl", { url: tidy(text) || null });
  };
  return html`<details class="plugin-more" ref=${place}>
    <summary><${Icon} name="chevron" size=${11} />Advanced</summary>
    <form class="row env-connect" autocomplete="off" onSubmit=${save}>
      <label class="entry">Connect server
        <input name="connectUrl" value=${text} autocomplete="off" spellcheck="false" placeholder="https://guccibot-connect.example.workers.dev" onInput=${(event) => setText(event.target.value)} />
      </label>
      <button class="push" disabled=${tidy(text) === address}>Save</button>
    </form>
    <div class="row about"><span>Pairing codes go through a small server of your own. <button class="link" onClick=${() => openLink(guide)}>How to set it up</button></span></div>
  </details>`;
}

/** `again` has the name and address of a computer that needs a new link. */
function LinkComputer({ again, address, onClose }) {
  const [by, setBy] = useState("code"), [server, setServer] = useState(address), [code, setCode] = useState("");
  const [name, setName] = useState(again.name ?? ""), [url, setUrl] = useState(again.url ?? ""), [hasSecret, setHasSecret] = useState(false);
  const [isBusy, setBusy] = useState(false), [error, setError] = useState(""), [linked, setLinked] = useState(null);
  const secret = useRef(), form = useRef(), isCode = by === "code", [asksServer] = useState(!address);
  useLayoutEffect(() => form.current.querySelector(linked ? ".default" : error ? "input:is([name=code], [name=secret])" : ".entry input")?.focus({ preventScroll: true }), [by, linked, error]);
  const isReady = isCode ? code.trim() && tidy(server) : url.trim() && hasSecret;
  const submit = async (event) => {
    event.preventDefault();
    if (linked) return onClose();
    if (!isReady || isBusy) return;
    setBusy(true);
    setError("");
    try {
      if (isCode && tidy(server) !== address) await act("setConnectUrl", { url: tidy(server) });
      setLinked(await linkEnvironment(isCode ? { name: "", url: "", secret: "", code: code.trim() }
        : { name: name.trim(), url: tidy(url), secret: secret.current.value.trim(), code: null }));
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "Couldn’t link that computer.");
    } finally {
      setBusy(false);
    }
  };
  const title = again.name ? `Link ${again.name} again` : "Link a computer";
  const field = (label, value, set, more) => html`<label class="entry" key=${more.name}>${label}
    <input value=${value} autocomplete="off" spellcheck="false" autocapitalize="off" disabled=${isBusy} ...${more} onInput=${(event) => set(event.target.value)} /></label>`;
  return html`<${Dialog} class="sheet onboarding brief" label=${title} onClose=${onClose}>
    <form ref=${form} autocomplete="off" onSubmit=${submit}>
      <div class="onboard-head">
        <${Tile} id="t3code" size=${40} />
        <div><h2>${title}</h2><small>So a bot can live there</small></div>
        <button type="button" class="tool" aria-label="Close" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
      </div>
      ${linked ? html`<div class="onboard-step finish" key="done">
          <span class="onboard-mark"><${Icon} name="check" size=${22} line=${2.4} /></span>
          <h3><${Shown} text=${linked} /> is linked</h3>
          <p>To move a bot there, open Bot settings → Bot Profile and pick it as the Home environment.</p>
        </div>`
      : html`<div class="onboard-step" key="form">
          <div class="segments" role="radiogroup" aria-label="How to link">
            <label><input type="radio" name="link-by" value="code" checked=${isCode} onChange=${() => { setError(""); setBy("code"); }} /><span>Pairing code</span></label>
            <label><input type="radio" name="link-by" value="address" checked=${!isCode} onChange=${() => { setError(""); setBy("address"); }} /><span>Address and secret</span></label>
            <${Glide} to=":checked + span" />
          </div>
          ${isCode ? html`
            <p>Run <code>guccibot-node pair</code> on the other computer and type the code it gives you.</p>
            ${asksServer && field("Connect server", server, setServer, { name: "server", placeholder: "https://guccibot-connect.example.workers.dev" })}
            ${field("Pairing code", code, setCode, { name: "code", class: "env-code-input", placeholder: "6 letters or digits" })}`
          : html`
            <p>For a computer you can reach directly, such as on your own network.</p>
            ${field("Address", url, setUrl, { name: "url", placeholder: "http://192.168.1.20:3789" })}
            <label class="entry" key="secret">Secret
              <input ref=${secret} name="secret" type="password" autocomplete="off" spellcheck="false" disabled=${isBusy} placeholder="From node.json on that computer" onInput=${(event) => setHasSecret(!!event.target.value.trim())} />
            </label>
            ${field("Name", name, setName, { name: "name", placeholder: "Its own name, if you leave this empty" })}`}
          <${Trouble} text=${error} />
        </div>`}
      <div class="onboard-foot">${linked ? html`<button class="push large default">Done</button>`
        : html`<button type="button" class="push large" onClick=${onClose}>Cancel</button><button class="push large default" disabled=${!isReady || isBusy}>${isBusy ? "Linking…" : "Link"}</button>`}</div>
    </form>
  </${Dialog}>`;
}

export const t3code = {
  id: "t3code", name: "T3 Code", about: "Start, follow and answer coding threads, also on your other computers.",
  isThere: () => true, isOff: ({ view }) => !view.isUsable, offer: ({ view }) => why(view),
  status, Setup, Manage, cancel: () => act("cancelConnect"),
};
