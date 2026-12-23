// Homes and devices: where the bots live, and what may look at them. See docs/homes.md.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { cancelInvite, checkUpdate, forgetHome, inviteDevice, joinHome, otherHome, removeDevice, renameHere, scanCode, shareHere, switchHome, useHomes } from "./app.js";
import { AccountPart, Asks } from "./account.js";
import { Icon } from "./icons.js";
import { Field, isMac, Row, Shown, Switch, Turning } from "./parts.js";
import { Confirm, CopyButton, Part, Trouble } from "./plugin-parts.js";

const kinds = { mac: ["Mac", "laptop"], windows: ["Windows PC", "monitor"], linux: ["Linux computer", "environments"], ios: ["iPhone or iPad", "smartphone"], android: ["Android", "smartphone"] };
export const kindOf = (kind) => kinds[kind] ?? ["Device", "monitor"];

/** The view on a phone, or on a computer that uses another home and has no microphone. Neither can talk to the bots, so
 * there's nothing to set about the hotkey or the microphone. A phone has no tray, start at login or updates of its own either. */
export const forDevice = (view, homes) => {
  if (!homes || homes.here && !(otherHome(homes) && !view.hasMicrophone)) return view;
  const isPhone = !homes.here;
  return { ...view, onlyShows: true, isPhone, hasMicrophone: false, hasHotkey: false, canDictate: false, canLaunchAtLogin: !isPhone && view.canLaunchAtLogin };
};

const time = (at) => at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
/** Such as "since 14:02", or "on 22 Dec" for another day. */
export function when(iso, word, ofDay = word) {
  const at = new Date(iso);
  if (!iso || Number.isNaN(at.getTime())) return "";
  return at.toDateString() === new Date().toDateString() ? ` ${word} ${time(at)}` : ` ${ofDay} ${at.toLocaleDateString([], { day: "numeric", month: "short" })}`;
}

/** The code in what was typed or pasted, as `7KQ4-M2XP`. A link with more in it stays whole, for the app to read. */
export function codeOf(text) {
  const link = /^guccibot:\/\/join\/(.+?)\/?$/i.exec(text.trim()), code = (link ? link[1] : text).replace(/[\s\-–—]/g, "").toUpperCase();
  return /^[A-Z0-9]{8}$/.test(code) ? `${code.slice(0, 4)}-${code.slice(4)}` : link ? text.trim() : null;
}

/** The last link from outside that a page opened for. Closing that page doesn't bring it back. */
let taken = null;
/** Calls `show` once for each code to join with that something outside GucciBot handed over. It then waits in the field for
 * the user, as any website can do that. Nothing is taken while `homes` isn't there. */
export function useOffered(homes, show) {
  useEffect(() => {
    if (!homes || homes.offered === taken) return;
    taken = homes.offered;
    if (taken) show();
  }, [homes?.offered, !homes]);
}

/** Asks a command of the app for something, and keeps what it says when it can't. The third says whether it's at it. */
export function useAsk() {
  const [trouble, setTrouble] = useState(""), [isBusy, setBusy] = useState(false);
  const ask = async (work) => {
    setTrouble("");
    setBusy(true);
    try {
      await work;
    } catch (reason) {
      setTrouble(typeof reason === "string" ? reason : "That didn’t work. Try again.");
    }
    setBusy(false);
  };
  return [trouble, ask, isBusy];
}

/** Whether the home in use is out of reach. Nothing shows it before two seconds, so a short gap stays unseen. */
export function useAway(homes) {
  const home = otherHome(homes), is = home?.standing.is ?? "connected", isAway = is !== "connected";
  const [isLate, setLate] = useState(false), last = useRef(null);
  useLayoutEffect(() => {
    if (!isAway) return;
    const timer = setTimeout(() => setLate(true), 2000);
    return () => (clearTimeout(timer), setLate(false));
  }, [isAway, home?.id]);
  if (!isAway || last.current?.id !== home.id) last.current = null;
  // It tries again and again, which doesn't change what there is to say.
  if (is === "offline") last.current = home;
  return isAway ? { ...(is === "connecting" && last.current || home), isShown: isLate || is === "refused" } : null;
}

/** What to say about a home that can't be reached, and what's being tried. */
export function awayWords({ name, standing: { is, since, why, fix } }) {
  if (is === "refused") return { about: why, title: fix === "updateHere" ? "GucciBot needs an update here" : fix === "updateHome" ? `GucciBot needs an update on ${name}` : `${name} didn’t let this device in` };
  if (is === "offline") return { title: `Can’t reach ${name}${when(since, "since")}`, about: "Still trying, on your network and over the internet. Check that it’s on." };
  return { title: `Connecting to ${name}…`, about: "Trying your network and the internet." };
}

/** The way on, where it isn't just waiting. */
export function AwayFix({ away, onDevices, kind = "" }) {
  // A phone gets its updates elsewhere.
  const isPhone = !useHomes()?.here;
  return away.standing.fix === "join" ? html`<button class=${`push ${kind}`} onClick=${onDevices}>Join again…</button>`
    : away.standing.fix === "updateHere" && !isPhone && html`<button class=${`push ${kind}`} onClick=${checkUpdate}>Check for updates</button>`;
}

/** The line at the top of the chat. It's always there for screen readers, which only say what changes. */
export function AwayLine({ away, onDevices }) {
  const words = away?.isShown && awayWords(away), isRefused = away?.standing.is === "refused";
  return html`<div class="away" role="status" data-refused=${words && isRefused ? "" : null}>${words && html`<div>
    ${isRefused ? html`<${Icon} name="warning" size=${14} />` : html`<${Turning} />`}
    <span><strong><${Shown} text=${words.title} /></strong>${words.about && html`<small><${Shown} text=${words.about} /></small>`}</span>
    <${AwayFix} away=${away} onDevices=${onDevices} />
  </div>`}</div>`;
}

/** Which home the window shows, at the end of the sidebar. */
export const HomeButton = ({ home, isAway, onClick }) => home && html`
  <button class="tool home-button" title=${`Your bots live on ${home.name}`} aria-label=${`Your bots live on ${home.name}. Devices`} onClick=${onClick}>
    <i data-away=${isAway ? "" : null} /><span>${home.name}</span></button>`;

/** How long the button stays off after a code came from outside, so a click meant for something else can't join with it. */
const settling = 600;

/** Joins a home with the code it shows, and goes there. `offered` is a code from outside to start with. */
export function JoinHome({ homes, label = "Join", autofocus, offered = homes.offered }) {
  const came = offered ? codeOf(offered) ?? offered : null;
  const field = useRef(), [text, setText] = useState(came ?? ""), [isReady, setReady] = useState(true), [isAsked, setAsked] = useState(false), [isWrong, setWrong] = useState(false), [refused, ask] = useAsk();
  const { joining } = homes, isBusy = joining?.is === "asking";
  const trouble = isWrong ? "That isn’t a code. It has 8 letters and numbers, such as 7KQ4-M2XP." : refused || isAsked && joining?.is === "failed" && joining.why;
  // Not after a code from outside, or an Enter that was meant for a message could join.
  useLayoutEffect(() => { if (autofocus && !came) field.current.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    setReady(!came);
    if (!came) return;
    setText(came);
    setWrong(false);
    field.current.form.scrollIntoView({ block: "center" });
    const wait = setTimeout(() => setReady(true), settling);
    return () => clearTimeout(wait);
  }, [came]);
  useEffect(() => {
    if (!isAsked || joining?.is !== "joined") return;
    if (homes.current !== joining.id) ask(switchHome(joining.id));
    // Each code works once.
    setText("");
    setAsked(false);
  }, [joining]);
  // What to type again comes first after trouble.
  useEffect(() => { if (trouble && !isBusy) field.current.focus({ preventScroll: true }); }, [trouble, isBusy]);
  const type = (event) => {
    const { value } = event.target, code = codeOf(value);
    setWrong(false);
    setText(!code || code.includes(":") ? value : code);
  };
  const joinWith = (text) => {
    const code = codeOf(text);
    if (!code) return setWrong(true);
    setAsked(true);
    return joinHome(code);
  };
  const join = (event) => {
    event.preventDefault();
    if (!isBusy && isReady) ask(joinWith(text));
  };
  // They pointed the camera at it themselves, so there's nothing left to ask.
  const scan = () => ask(scanCode().then((found) => {
    if (!found) return;
    setText(codeOf(found) ?? found);
    setWrong(false);
    return joinWith(found);
  }));
  return html`<form class="join-home" autocomplete="off" onSubmit=${join}>
    ${came && text === came && html`<p class="join-from" role="status"><${Icon} name="info" size=${13} /><span>Something outside GucciBot, such as a website or a message, filled this in. Only join if it’s the code of your own computer.</span></p>`}
    <label class="entry">Code
      <input ref=${field} name="joinCode" value=${text} placeholder="7KQ4-M2XP" autocomplete="off" autocapitalize="characters" autocorrect="off" spellcheck="false" enterkeyhint="go"
        readonly=${isBusy} aria-invalid=${trouble ? "true" : null} aria-describedby="join-trouble" onInput=${type} />
    </label>
    ${homes.canScan && html`<button type="button" class="push scan-code" disabled=${isBusy} onClick=${scan}><${Icon} name="scan" size=${15} />Scan code</button>`}
    <button class="primary" disabled=${isBusy || !isReady || !text.trim()}>${isBusy ? "Joining…" : label}</button>
    <div id="join-trouble"><${Trouble} text=${trouble} /></div>
  </form>`;
}

/** The way there from App settings. */
export const DevicesEntry = ({ homes, onOpen }) => {
  const home = otherHome(homes), count = homes.here?.devices.length ?? 0;
  return html`<${Row} label=${home ? html`Your bots live on <${Shown} text=${home.name} />` : homes.here ? "Your bots live on this computer" : "Your bots’ home"}
      help=${home || !count ? "See the same bots and chats on your phone and other computers." : count === 1 ? "1 other device can use them." : `${count} other devices can use them.`}>
    <button class="push" onClick=${onOpen}>Open Devices<${Icon} name="chevron" size=${10} /></button>
  </${Row}>`;
};

export function DevicesPage({ homes, onBack, onClose }) {
  const heading = useRef(), { here } = homes, home = otherHome(homes);
  useLayoutEffect(() => heading.current.focus({ preventScroll: true }), []);
  return html`
    <${Asks} homes=${homes} />
    <div class="settings-head">
      ${onBack && html`<button class="tool plugin-back" aria-label="Back to App settings" title="App settings" onClick=${onBack}><${Icon} name="chevron" size=${14} /></button>`}
      <h2 tabindex="-1" ref=${heading}>Devices</h2>
      <button class="tool" aria-label="Close Devices" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
      <p class="plugins-lead">Your bots and chats live on one computer, their home. All your other devices show the same ones, live.</p>
    </div>
    <div class="scroll"><div class="preferences-page"><div class="settings-column">
      ${home && html`<${Joined} key=${home.id} at=${home} home=${home.id} place=${home.name} />`}
      ${here && html`<${Here} here=${here} /><${Joined} key="here" at=${here} place="this computer" />`}
      ${(here || homes.list.length > 0) && html`<${Homes} homes=${homes} />`}
      <${Part} icon="link" title=${homes.list.length || here ? "Join another home" : "Join a home"}>
        <p class="row about">On the computer your bots live on, open Settings → Devices, choose Add a device and enter its code here.</p>
        <${JoinHome} homes=${homes} />
      </${Part}>
      ${homes.account && html`<${AccountPart} homes=${homes} />`}
    </div></div></div>`;
}

/** Its firewall asks when GucciBot first waits for other devices, and in the words of Windows. */
const askedByWindows = isMac ? "" : " If Windows asks, let GucciBot use your network.";

/** This computer, as the others see it. */
function Here({ here }) {
  const [name, setName] = useState(here.name), [trouble, ask] = useAsk();
  useEffect(() => setName(here.name), [here.name]);
  const rename = () => {
    if (!name.trim()) setName(here.name);
    else if (name.trim() !== here.name) ask(renameHere(name.trim()));
  };
  const press = (event) => {
    if (event.key !== "Enter" || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    rename();
  };
  return html`<${Part} icon="laptop" title="This computer">
    <${Field} label="Name on your other devices" value=${name} onInput=${setName} onBlur=${rename} onKeyDown=${press} maxlength="60" spellcheck="false" />
    <${Switch} label="Other devices can join" isOn=${here.isShared} onChange=${(on) => ask(shareHere(on))}
      help=${(here.isShared ? "They only get in with a code from here. Turn it off to disconnect them all." : "No other device can reach the bots on this computer.") + askedByWindows} />
    <${Trouble} text=${trouble || here.problem} />
  </${Part}>`;
}

/** The devices that may use the bots of this computer, or of the `home` with this id, and how to add one. `place` is what
 * to call it. */
const Joined = ({ at, home, place }) => html`<${Part} icon="smartphone" title=${`Devices that joined ${place}`}>
  ${at.devices ? html`<${DeviceList} at=${at} home=${home} place=${place} />`
    : html`<p class="row about" role="status">They show here, and you can add one, once ${place} can be reached.</p>`}
</${Part}>`;

function DeviceList({ at: { invite, devices }, home, place }) {
  const [trouble, ask] = useAsk(), [leaving, setLeaving] = useState(null), [news, setNews] = useState("");
  // What came of the last code, once it's gone.
  const last = useRef(null);
  useEffect(() => {
    if (invite) {
      last.current ??= { known: devices.map(({ id }) => id) };
      last.current.until = invite.until;
      return setNews("");
    }
    if (!last.current) return;
    const { known, until, isCancelled } = last.current, added = devices.find(({ id }) => !known.includes(id));
    last.current = null;
    setNews(added ? `${added.name} was added.` : isCancelled || new Date(until) - Date.now() > 1500 ? "" : "The code ran out. Add a device again for a new one.");
  }, [invite, devices]);
  const cancel = () => {
    last.current.isCancelled = true;
    ask(cancelInvite(home));
  };
  return html`${devices.map((it) => html`<${Machine} key=${it.id} name=${it.name} icon=${kindOf(it.platform)[1]} isOn=${it.isOn}
        about=${`${it.isThis ? "This device" : kindOf(it.platform)[0]} · ${it.isOn ? "On now" : `Last seen${when(it.lastSeen, "at", "on") || " a while ago"}`}`}>
      <button class="push" aria-label=${`Remove ${it.name}`} onClick=${() => setLeaving(it)}>Remove</button>
    </${Machine}>`)}
    ${invite ? html`<${Invite} key=${invite.code} invite=${invite} onCancel=${cancel} />` : html`<div class="row add-device">
      <span>${devices.length ? "Add another one" : "No other device yet"}<small>Your phone or another computer${home && html`, to use the bots on <b><${Shown} text=${place} /></b>`}. The code works for 5 minutes.</small></span>
      <button class="push default" onClick=${() => ask(inviteDevice(home))}>Add a device</button></div>`}
    <div class="device-news" role="status">${news && html`<p>${news.endsWith("added.") && html`<${Icon} name="check" size=${12} line=${2.2} />`}<${Shown} text=${news} /></p>`}</div>
    <${Trouble} text=${trouble} />
    ${leaving && html`<${Confirm} title=${leaving.isThis ? "Remove this device?" : `Remove ${leaving.name}?`} label="Remove" onYes=${() => ask(removeDevice(leaving.id, home))} onClose=${() => setLeaving(null)}
      stops=${`${leaving.isThis ? "You" : "It"} can’t see or use the bots on ${place} ${leaving.isThis ? "from here " : ""}any more.`} stays="Your bots and chats stay. To let it in again, add it with a new code." />`}`;
}

/** A code to type elsewhere, in two groups, and spelled out for screen readers. */
export function CodeShown({ code, place }) {
  const groups = code.split("-");
  return html`<div class="invite-code selectable" ref=${place} tabindex="-1" role="group" aria-label=${`Code: ${groups.map((it) => [...it].join(" ")).join(", ")}`}>
    ${groups.map((it, i) => html`<span key=${i} aria-hidden="true">${it}</span>`)}</div>`;
}

export function TimeLeft({ until }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const left = Math.max(0, Math.round((new Date(until) - now) / 1000));
  // A screen reader would say it each second.
  return html`<span class="time-left" aria-live="off">${left ? `Good for ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}` : "Ran out"}</span>`;
}

/** The code to enter on the other device, for as long as it's good. */
function Invite({ invite: { code, qr, until }, onCancel }) {
  const shown = useRef();
  useEffect(() => {
    shown.current.focus({ preventScroll: true });
    shown.current.closest(".invite").scrollIntoView({ block: "nearest" });
  }, []);
  return html`<div class="invite">
    ${qr && html`<img src=${`data:image/svg+xml,${encodeURIComponent(qr)}`} alt="QR code with the same code" draggable=${false} />`}
    <div>
      <p>Open GucciBot on the other device, choose <b>On another computer of mine</b> and enter this code. A phone can also scan the picture.</p>
      <${CodeShown} code=${code} place=${shown} />
      <div class="invite-foot"><${TimeLeft} until=${until} />
        <${CopyButton} text=${code} label="code" /><button class="push" onClick=${onCancel}>Cancel</button></div>
    </div>
  </div>`;
}

const standings = {
  connected: ({ route }) => route === "relay" ? "Connected over the internet" : "Connected on your network",
  connecting: () => "Connecting…",
  offline: ({ since }) => `Can’t be reached${when(since, "since")}`,
  refused: ({ why }) => why,
};

/** Every home this device knows, to go to another one. */
function Homes({ homes: { current, list, here } }) {
  const [trouble, ask] = useAsk(), [leaving, setLeaving] = useState(null);
  const use = (id, name) => current === id ? html`<span class="connected"><${Icon} name="done" size=${13} />In use</span>`
    : html`<button class="push" aria-label=${`Use ${name}`} onClick=${() => ask(switchHome(id))}>Use</button>`;
  return html`<${Part} icon="home" title="Homes">
    ${here && html`<${Machine} name="This computer" icon="laptop" isOn about="With its own bots">${use("this", "this computer")}</${Machine}>`}
    ${list.map(({ id, name, kind, standing }) => html`<${Machine} key=${id} name=${name} icon=${kindOf(kind)[1]} isOn=${standing.is === "connected"} trouble=${standing.is === "refused"} about=${standings[standing.is](standing)}>
      ${use(id, name)}
      <button class="tool" aria-label=${`Forget ${name}`} title="Forget" onClick=${() => setLeaving({ id, name })}><${Icon} name="trash" size=${12} /></button>
    </${Machine}>`)}
    <${Trouble} text=${trouble} />
    ${leaving && html`<${Confirm} title=${`Forget ${leaving.name}?`} label="Forget" onYes=${() => ask(forgetHome(leaving.id))} onClose=${() => setLeaving(null)}
      stops=${`This device stops showing the bots and chats on ${leaving.name}.${leaving.id === current && here ? " You go back to the bots on this computer." : ""}`}
      stays="They stay there, and keep working. To see them here again, you need a new code." />`}
  </${Part}>`;
}

export const Machine = ({ name, icon, isOn, trouble, about, children }) => html`<div class="row env-row" role="group" aria-label=${name}>
  <span class="env-icon" data-online=${isOn ? "" : null} aria-hidden="true"><${Icon} name=${icon} size=${14} /></span>
  <div class="env-meta"><span class="env-name"><${Shown} text=${name} /></span><small class=${trouble ? "env-trouble" : null} role="status">${about}</small></div>
  ${children}
</div>`;
