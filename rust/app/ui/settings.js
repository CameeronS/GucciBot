import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, botNotes, copy, notionConnect, notionStatus, openMicrophoneSettings, pickBotFolder, pickIcon, saveElevenLabs, showLogs, showMicrophoneModes, useUpdate, useVersion } from "./app.js";
import { Appearance, Face, faceColor, Portrait, spectrum, Swatches } from "./face.js";
import { Icon } from "./icons.js";
import { Gmail } from "./mail.js";
import { Choice, ComputerChoice, Dialog, Field, Glide, HotkeyLabel, isDirect, isMac, microphoneHelp, Middle, Notice, runners, Turning } from "./parts.js";
import { SignInButton, SignInHelp, signInOf } from "./providers.js";
import { SkillConnections } from "./skill-connections.js";
import { SearchChoice } from "./search-choice.js";
import { VaultSettings } from "./vault.js";
import { Rules } from "./rules.js";
import { Rounds } from "./rounds.js";

const codeCommand = "t3 auth pairing create --ttl 5m";
const pauses = { short: "Short", normal: "Normal", long: "Long" };
const themes = { system: "System", light: "Light", dark: "Dark" };
/** The speeds the app offers, as multiples of a voice's own pace. */
const speeds = [0.7, 0.85, 1, 1.15, 1.3, 1.5];
const speedName = (speed) => (speed === 1 ? "Normal" : `${speed}×`);

function SpeechSpeed({ speed, defaultSpeed, onChange }) {
  const index = speeds.indexOf(speed ?? defaultSpeed);
  const name = speedName(speeds[index]);
  return html`<${Row} label="Speech speed">
    <div class="speech-speed">
      <input type="range" aria-label="Speech speed" min="0" max=${speeds.length - 1} value=${index}
        aria-valuetext=${speed == null ? `Default (${name})` : name}
        style=${{ "--progress": `${100 * index / (speeds.length - 1)}%` }}
        onInput=${(event) => onChange(speeds[event.target.valueAsNumber])} />
      <span>${name}</span>
      ${defaultSpeed != null && html`<button class="push" type="button" disabled=${speed == null}
        title=${`Use the default speech speed (${speedName(defaultSpeed)})`} onClick=${() => onChange(null)}>Default</button>`}
    </div>
  </${Row}>`;
}
const alerts = { on: "On", quiet: "Badges only", off: "Off" };
const speechModels = {
  eleven_flash_v2_5: "Flash v2.5 · Fast",
  eleven_multilingual_v2: "Multilingual v2 · Natural",
  eleven_v3: "Eleven v3 · Expressive",
};
const speechFormats = { mp3: "44.1 kHz · MP3", pcm: "24 kHz · PCM" };

const groups = {
  mic: "Voice input", voice: "Speech", bell: "Notifications", monitor: "Bots & computer", plug: "Connections", environments: "Environments", mail: "Gmail", palette: "App",
  robot: "Identity", book: "Notebook", brain: "Brain & voice", chat: "Replies", folder: "Workspace", apps: "Skills", key: "Notion",
};

const Heading = ({ icon, suffix = "" }) => html`
  <h3 id=${`settings-${icon}`} tabindex="-1"><${Icon} name=${icon} size=${13} />${groups[icon]}${suffix}</h3>`;

const Section = ({ icon, suffix, children, ...more }) => html`
  <section ...${more}>
    <${Heading} icon=${icon} suffix=${suffix} />
    <div class="settings-card">${children}</div>
  </section>`;

const sectionsOf = (page, view) => page === "profile" ? ["robot", "apps", "book", "brain", "chat", "folder", "key"]
  : ["mic", "voice", "bell", view.agents && "monitor", "plug", "environments", view.mail && "mail", "palette"].filter(Boolean);

/** The section that's in view in `pane`, and a way to go to another one. */
function useSections(pane, sections) {
  const [current, setCurrent] = useState(sections[0]), picked = useRef(false);
  useLayoutEffect(() => {
    const box = pane.current;
    if (!box) return;
    const look = () => {
      if (picked.current) return;
      const { top } = box.getBoundingClientRect(), most = box.scrollHeight - box.clientHeight, reach = Math.min(most, box.clientHeight);
      // The last sections can't get to the top, so near the end the line that counts moves down to them.
      const line = 48 + (box.clientHeight - 48) * (reach > 0 ? Math.max(0, (box.scrollTop - most + reach) / reach) : 0);
      setCurrent(sections.findLast((id) => document.getElementById(`settings-${id}`)?.getBoundingClientRect().top - top <= line) ?? sections[0]);
    };
    // A section the user picked stays the current one until they scroll themselves.
    const release = () => { picked.current = false; };
    const byHand = ["wheel", "touchmove", "pointerdown", "keydown"];
    look();
    box.addEventListener("scroll", look, { passive: true });
    for (const event of byHand) box.addEventListener(event, release, { passive: true });
    return () => {
      box.removeEventListener("scroll", look);
      for (const event of byHand) box.removeEventListener(event, release);
    };
  }, [sections.join()]);
  const jump = (id) => {
    const target = document.getElementById(`settings-${id}`);
    picked.current = true;
    setCurrent(id);
    target.focus({ preventScroll: true });
    target.scrollIntoView({ block: "start", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  };
  return [current, jump];
}

const JumpTo = ({ sections, onJump }) => html`
  <${SearchChoice} label="Jump to section" placeholder="Jump to" value="" onChange=${onJump}
    items=${sections.map((value) => ({ value, label: groups[value] }))} />`;

/** The same as a list, where there's room for it next to the sections. */
const SectionList = ({ sections, current, onJump }) => html`
  <div class="section-list" role="navigation" aria-label="Jump to section">
    ${sections.map((id) => html`
      <button key=${id} type="button" aria-current=${current === id ? "true" : null} onClick=${() => onJump(id)}><${Icon} name=${id} size=${13} />${groups[id]}</button>`)}
    <${Glide} to="[aria-current]" />
  </div>`;

/** Copies `text` and says so for a moment. */
function CopyButton({ text }) {
  const [copied, setCopied] = useState(false), timer = useRef();
  useEffect(() => () => clearTimeout(timer.current), []);
  const press = () => {
    copy(text);
    setCopied(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), 1600);
  };
  return html`<button type="button" class="push copies" data-copied=${copied ? "" : null} onClick=${press}>
    <${Icon} key=${copied} name=${copied ? "check" : "copy"} size=${11} /><span aria-live="polite">${copied ? "Copied" : "Copy"}</span>
  </button>`;
}

export function Settings({ view, chat, bot, page, setPage, suspended, speech, open, onClose }) {
  const version = useVersion(), heading = useRef(), pane = useRef();
  const [rule, setRule] = useState("");
  const app = page === "settings";
  const settings = page !== "rules" && page !== "rounds";
  const activeBot = chat.caller || bot;
  const team = view.groups.some((group) => group.id === activeBot.group && group.isTeam);
  const target = settings ? activeBot : bot;
  const sections = sectionsOf(page, view), [current, jump] = useSections(pane, app ? sections : []);
  const close = settings ? "Close Settings" : page === "rules" ? "Close Rules" : "Close Rounds";
  useLayoutEffect(() => {
    if (page !== "rules" && !document.activeElement.closest(".settings-tabs, dialog")) heading.current.focus({ preventScroll: true });
  }, [page]);
  const tab = (id, name, icon) => html`
    <label><input type="radio" name="page" value=${id} checked=${page === id} onChange=${() => setPage(id)} /><span><${Icon} name=${icon} size=${12} />${name}</span></label>`;
  return html`
    <aside id=${app ? "app-settings" : "bot-panel"} class=${app ? "app-settings settings" : settings ? "bot-panel settings" : "bot-panel"}
      aria-label=${app ? "App settings" : "Bot settings"} data-page=${page}>
      <div class="settings-head">
        <h2 tabindex="-1" ref=${heading}>${app ? "App settings" : target.name}</h2>
        ${(app || page === "profile") && html`<${JumpTo} key=${page} sections=${sections} onJump=${jump} />`}
        <button class="tool" aria-label=${close} title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
        ${!app && html`<div class="settings-tabs" role="radiogroup" aria-label="Settings">
          ${tab("profile", "Bot Profile", "robot")}${tab("vault", "Vault", "lock")}
          ${tab("rules", "Rules", "rules")}${tab("rounds", "Rounds", "rounds")}
          <${Glide} to=":checked + span" />
        </div>`}
        ${!app && chat.caller && html`<p class="call-scope">Profile and Vault apply to ${activeBot.name} on the call. Rules and Rounds apply to ${bot.name}.</p>`}
      </div>
      ${settings && view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
      ${settings && html`<div class="scroll" key=${page} ref=${pane}><div class="preferences-page">${app ? html`
          <${SectionList} sections=${sections} current=${current} onJump=${jump} />
          <${General} view=${view} version=${version} speech=${speech} />`
        : page === "vault" ? html`<${VaultSettings} key=${activeBot.id} bot=${activeBot} agents=${view.agents} team=${team} />`
        : html`<${Profile} onClose=${onClose} key=${activeBot.id} view=${view} bot=${activeBot} speech=${speech} />`}</div></div>`}
      ${(page === "rules" || suspended === "rules") && html`<${Rules} view=${chat} bot=${bot} open=${open}
        suspended=${page !== "rules"} text=${rule} setText=${setRule} />`}
      ${(page === "rounds" || suspended === "rounds") && html`<${Rounds} key=${`${bot.id}:${bot.away}`} view=${chat} bot=${bot} open=${open}
        suspended=${page !== "rounds"} onClose=${onClose} />`}
    </aside>`;
}

const Row = ({ label, title, help, children }) => html`
  <div class="row" title=${title}><span>${label}${help && html`<small>${help}</small>`}</span>${children}</div>`;
const Switch = ({ label, help, isOn, onChange }) => html`
  <label class="row">
    <span>${label}${help && html`<small>${help}</small>`}</span>
    <input type="checkbox" role="switch" checked=${isOn} onChange=${(event) => onChange(event.target.checked)} />
  </label>`;
const Segments = ({ label, options, value, onChange }) => html`
  <${Row} label=${label}>
    <div class="segments" role="radiogroup" aria-label=${label}>
      ${Object.entries(options).map(([id, name]) => html`
        <label><input type="radio" name=${label} value=${id} checked=${value === id} onChange=${() => onChange(id)} /><span>${name}</span></label>`)}
      <${Glide} to=":checked + span" />
    </div>
  </${Row}>`;

const General = ({ view, version, speech }) => html`
  <div class="settings-column">
    <${Section} icon="mic">
      ${view.hasMicrophone ? html`
        <${Row} label="Hold to talk" help="Tap twice for hands-free talk. Tap again to send or press Esc to cancel.">
          <${Recorder} keys=${view.shortcut} />
        </${Row}>
        <${Switch} label="Keep microphone ready" help="Your microphone stays in use so you can speak right away."
          isOn=${view.keepsReady} onChange=${(on) => act("keepReady", { on })} />` : html`
        <${Row} label="Microphone off" help=${microphoneHelp}>
          <button class="push" title=${microphoneHelp} onClick=${openMicrophoneSettings}><${Icon} name="micOff" size=${12} />Microphone Settings…</button>
        </${Row}>`}
      <${Segments} label="Reply after" options=${pauses} value=${view.pause} onChange=${(pause) => act("choosePause", { pause })} />
      ${isMac && view.isHandsFree && !view.isMuted && html`
        <${Row} label="Voice isolation" title="Choose Voice Isolation to filter out nearby voices and TV audio."><button class="push" onClick=${showMicrophoneModes}>Microphone Mode…</button></${Row}>`}
    </${Section}>
    <${Section} icon="voice">
      <${SpeechSpeed} speed=${view.speed} onChange=${(speed) => act("chooseSpeed", { speed })} />
      <${ElevenLabs} status=${speech} ready=${view.phase.is === "ready"} />
    </${Section}>
    <${Section} icon="bell">
      <${Switch} label="Announce thread updates in calls" isOn=${view.speaksUp} onChange=${(on) => act("speakUp", { on })} />
      <${Segments} label="Bot alerts" options=${alerts} value=${view.alerts} onChange=${(alerts) => act("chooseAlerts", { alerts })} />
    </${Section}>
    ${view.agents && html`
      <${Section} icon="monitor">
        <${Choice} label="Run bots with" value=${view.agents.isUndecided ? "" : view.agents.runner}
          shown=${view.agents.isUndecided ? "Not chosen yet" : runners[view.agents.runner]}
          disabled=${view.phase.is === "loading" || view.agents.isUndecided} onChange=${(runner) => act("runWith", { runner })}>
          ${view.agents.isUndecided && html`<option value="">Not chosen yet</option>`}
          ${Object.entries(runners).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
        </${Choice}>
        ${view.agents.switchBlocked && html`<div class="row about" role="alert">A bot is still busy. Let it finish or stop it, then choose the runner again.</div>`}
        ${isDirect(view) && html`<${Direct} agents=${view.agents} provider=${signInOf(view)} isConnected=${view.isConnected} />`}
        <${ComputerChoice} label="Commands and actions" agents=${view.agents} computer=${view.agents.computer}
          onChange=${(computer) => act("chooseComputer", { computer })} />
      </${Section}>`}
    <${Section} icon="plug">
      <${Row} label="T3 Code">${view.isConnected
        ? html`<span class="connected"><${Icon} name="done" size=${13} />Connected</span>`
        : html`<button class="push" disabled=${!view.isUsable || view.isConnecting} onClick=${() => act("connect")}>${view.isConnecting ? "Waiting…" : "Connect…"}</button>`}</${Row}>
      ${view.isConnecting ? html`
        <div class="row about"><span>Run this command in Terminal. Paste the code in the browser and choose <b>Full access</b>.</span></div>
        <div class="row command"><code class="selectable">${codeCommand}</code><${CopyButton} text=${codeCommand} /></div>`
        : !view.isConnected && html`<div class="row about">${isDirect(view) || view.agents?.isUndecided
          ? "Optional. Connect so your bots can start, follow and answer\u00a0threads."
          : "Connect for image attachments, faster replies and access to linked\u00a0machines."}</div>`}
    </${Section}>
    <${Environments} view=${view} />
    ${view.mail && html`<div class="mail-settings"><${Heading} icon="mail" /><${Gmail} mail=${view.mail} /></div>`}
    <${AppPreferences} view=${view} version=${version} />
  </div>`;

const ownIcon = (color) => `app-icons/${isMac ? "mac" : "windows"}-${color}.webp`;

/** GucciBot's icon in the Dock or taskbar: its own in one of the colors, or the current bot. */
function AppIcon({ icon, bot, onChange }) {
  const color = icon.color;
  useEffect(() => spectrum.forEach((i) => { new Image().src = ownIcon(i); }), []);
  return html`<div class="row tall app-icon">
    <span><span>App icon<small>${isMac ? "In the Dock" : "On the taskbar"} while GucciBot is\u00a0open.</small></span>
      <span key=${color ?? "bot"} class="app-icon-now" aria-hidden="true">
        ${icon === "bot" ? html`<${Face} bot=${bot} size=${48} still />` : html`<img src=${ownIcon(color)} alt="" decoding="sync" draggable=${false} />`}
      </span></span>
    <${Swatches} label="App icon" name="app-icon" color=${color} onPick=${(color) => onChange({ color })}>
      <label title="Current bot" style=${{ "--color": faceColor(bot) }}>
        <input type="radio" name="app-icon" aria-label="Current bot" checked=${icon === "bot"} onChange=${() => onChange("bot")} />
        <span><${Face} bot=${bot} size=${22} still /></span>
      </label>
    </${Swatches}>
  </div>`;
}

function AppPreferences({ view, version }) {
  const isDevelopment = useUpdate()?.stage === "development";
  return html`
    <${Section} icon="palette">
      ${view.canLaunchAtLogin && html`<${Switch} label="Launch GucciBot at login" isOn=${view.launchAtLogin} onChange=${(enabled) => act("launchAtLogin", { enabled })} />`}
      <${Choice} label="Appearance" value=${view.theme} shown=${themes[view.theme]} onChange=${(theme) => act("chooseTheme", { theme })}>
        ${Object.entries(themes).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
      </${Choice}>
      <${AppIcon} icon=${view.appIcon} bot=${view.bots.find(({ id }) => id === view.current) ?? view.bots[0]} onChange=${(icon) => act("chooseAppIcon", { icon })} />
      ${version && html`<${Row} label="GucciBot version"><span class="value selectable">${version}${isDevelopment && " (dev build)"}</span></${Row}>`}
      <${Row} label="Logs" title="What GucciBot wrote down about errors and why it closed. Your messages aren’t in it."><button class="push" onClick=${showLogs}>${isMac ? "Show in Finder" : "Open folder"}</button></${Row}>
      <${Switch} label=${isMac ? "Show in menu bar" : "Show in system tray"} isOn=${view.showsInTray} onChange=${(on) => act("showInTray", { on })} />
    </${Section}>`;
}

/** Linked machines, pairing code generation, and direct URL linking. */
function Environments({ view }) {
  const [linking, setLinking] = useState(false);
  const [mode, setMode] = useState("code");
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [secret, setSecret] = useState("");
  const [connectUrl, setConnectUrl] = useState(view.connectUrl ?? "");
  useEffect(() => setConnectUrl(view.connectUrl ?? ""), [view.connectUrl]);
  const environments = view.environments ?? [];
  const pairing = view.pairing ?? null;
  const connectDirty = connectUrl.trim().replace(/\/+$/, "") !== (view.connectUrl ?? "");
  const saveConnectUrl = (event) => {
    event.preventDefault();
    act("setConnectUrl", { url: connectUrl.trim() || null });
  };
  const expiryLabel = pairing?.expiresAt
    ? `Expires at ${new Date(pairing.expiresAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}`
    : "Expires in 5 minutes";
  const reset = () => {
    setCode("");
    setName("");
    setUrl("");
    setSecret("");
    setLinking(false);
  };
  const submit = (event) => {
    event.preventDefault();
    if (mode === "code") {
      if (!code.trim()) return;
      act("linkEnvironment", { name: "", url: "", secret: "", code: code.trim() });
    } else {
      if (!url.trim() || !secret.trim()) return;
      act("linkEnvironment", { name: name.trim(), url: url.trim(), secret: secret.trim(), code: null });
    }
    reset();
  };
  const machine = (icon, isOnline, children) => html`
    <span class="env-icon" data-online=${isOnline ? "" : null} aria-hidden="true"><${Icon} name=${icon} size=${14} /></span>
    <div class="env-meta">${children}</div>`;
  return html`
    <${Section} icon="environments" class="environments">
      <div class="row env-row">
        ${machine("laptop", true, html`<span class="env-name">This machine</span>`)}
        <span class="connected">Online</span>
      </div>
      ${environments.map((env) => html`
        <div class="row env-row" key=${env.id}>
          ${machine("monitor", env.online, html`
            <div class="env-title">
              <span class="env-name">${env.name}</span>
              ${env.online
                ? env.latencyMs != null && html`<span class="env-state online">${env.latencyMs} ms</span>`
                : html`<span class="env-state">Offline</span>`}
            </div>
            ${(env.runners ?? []).length > 0 && html`
              <small class="env-runners">${env.runners.map((runner) => html`<span key=${runner}>${runners[runner] ?? runner}</span>`)}</small>`}`)}
          <button class="link danger" onClick=${() => act("unlinkEnvironment", { id: env.id })}>Unlink</button>
        </div>`)}
      <form class="row env-connect" autocomplete="off" onSubmit=${saveConnectUrl}>
        <label class="entry">Connect server
          <input name="connectUrl" value=${connectUrl} autocomplete="off" spellcheck="false"
            placeholder="https://guccibot-connect.your-subdomain.workers.dev"
            onInput=${(event) => setConnectUrl(event.target.value)} />
        </label>
        <button class="push" disabled=${!connectDirty}>Save</button>
      </form>
      <div class="row env-actions">
        <button class="push" onClick=${() => act("createPairingCode")}><${Icon} name="key" size=${11} />Pair this machine</button>
        <button class="push" onClick=${() => setLinking(!linking)}>${!linking && html`<${Icon} name="link" size=${11} />`}${linking ? "Cancel" : "Link machine"}</button>
      </div>
      ${pairing && html`
        <div class="env-pair-card" role="status">
          <div class="env-pair-info">
            <span>Pairing code</span>
            <code class="env-pair-code selectable">${pairing.code}</code>
            <small>${expiryLabel}</small>
          </div>
          <div class="env-pair-buttons">
            <${CopyButton} key=${pairing.code} text=${pairing.code} />
            <button class="link" onClick=${() => act("dismissPairingCode")}>Dismiss</button>
          </div>
        </div>`}
      ${linking && html`
        <form class="credentials env-link-form" autocomplete="off" onSubmit=${submit}>
          <div class="segments" role="radiogroup" aria-label="Link method">
            <label><input type="radio" name="link-mode" value="code" checked=${mode === "code"} onChange=${() => setMode("code")} /><span>Pairing code</span></label>
            <label><input type="radio" name="link-mode" value="direct" checked=${mode === "direct"} onChange=${() => setMode("direct")} /><span>Direct URL</span></label>
            <${Glide} to=":checked + span" />
          </div>
          ${mode === "code" ? html`
            <label class="entry" key="code">Pairing code
              <input name="code" class="env-code-input" value=${code} autocomplete="off" spellcheck="false" required placeholder="Paste 6-digit pairing code"
                onInput=${(event) => setCode(event.target.value)} />
            </label>` : html`
            <label class="entry" key="name">Machine name
              <input name="name" value=${name} autocomplete="off" placeholder="e.g. Mac Studio"
                onInput=${(event) => setName(event.target.value)} />
            </label>
            <label class="entry" key="url">URL
              <input name="url" value=${url} autocomplete="off" spellcheck="false" required placeholder="http://127.0.0.1:4242"
                onInput=${(event) => setUrl(event.target.value)} />
            </label>
            <label class="entry" key="secret">Shared secret
              <input name="secret" type="password" value=${secret} autocomplete="off" spellcheck="false" required placeholder="Shared secret"
                onInput=${(event) => setSecret(event.target.value)} />
            </label>`}
          <div>
            <button type="button" class="link" onClick=${reset}>Cancel</button>
            <button class="primary" disabled=${mode === "code" ? !code.trim() : (!url.trim() || !secret.trim())}>Link machine</button>
          </div>
        </form>`}
    </${Section}>`;
}

/** The agent that was found, or why there's none. */
const Direct = ({ agents, provider, isConnected }) => {
  const about = [
    agents.runner === "antigravity" && "Gemini runs through Antigravity\u00a0ACP.",
    !isConnected && "To let bots start threads, connect T3\u00a0Code.",
    agents.runner === "codex" && "Codex runs commands through\u00a0GucciBot.",
  ].filter(Boolean).join(" ");
  return html`
  ${provider?.is === "signingIn" ? html`
    <div class="row signing-in-row"><span role="status"><${Turning} />Continue in your browser.</span><${SignInButton} provider=${provider} /></div>
    <${SignInHelp} provider=${provider} />`
    : provider ? html`
    <div class="row trouble" role="alert"><span>${provider.problem ?? agents.problem}</span><${SignInButton} provider=${provider} /></div>`
    : agents.problem ? html`
    <div class="row trouble" role="alert"><span>${agents.problem}</span><button class="push" onClick=${() => act("checkAgents")}>Try again</button></div>`
    : html`<${Row} label="Agent">${agents.found
      ? html`<span class="connected selectable"><${Icon} name="done" size=${13} />${agents.found}</span>`
      : html`<span class="value" role="status">Looking for ${runners[agents.runner]}…</span>`}</${Row}>`}
  ${about && html`<div class="row about">${about}</div>`}`;
};

/** Editing a new key is opt-in. The saved key is never read back into a form. */
function ElevenLabs({ status, ready }) {
  const [voice, setVoice] = useState(null), [hasInput, setHasInput] = useState(false);
  const [busy, setBusy] = useState(false), [error, setError] = useState(""), [forget, setForget] = useState(false);
  const key = useRef();
  const editing = voice !== null;
  const { enabled, hasKey, voiceId, problem, playback = { model: "eleven_flash_v2_5", format: "mp3" } } = status || {};
  const on = enabled || (editing && !hasKey);
  const edit = (value) => {
    setError("");
    setHasInput(false);
    setForget(false);
    setVoice(value);
  };
  useLayoutEffect(() => {
    if (editing) key.current.focus();
  }, [editing]);

  const save = async (settings) => {
    setBusy(true);
    setError("");
    try {
      await saveElevenLabs(settings);
      edit(null);
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "Couldn’t save ElevenLabs settings.");
    } finally {
      setBusy(false);
    }
  };
  const toggle = () => {
    if (!hasKey) edit(editing ? null : "");
    else save({ enabled: !enabled, apiKey: null, voiceId });
  };
  const choose = (label, field, choices) => html`
    <${Choice} label=${label} value=${playback[field]} shown=${choices[playback[field]]} disabled=${busy || !ready}
      onChange=${(value) => save({ enabled, voiceId, apiKey: null, playback: { ...playback, [field]: value } })}>
      ${Object.entries(choices).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
    </${Choice}>`;
  const submit = (event) => {
    event.preventDefault();
    if (!busy) save({ enabled: on, apiKey: key.current.value.trim() || null, voiceId: voice.trim() });
  };

  return html`
    <div class="row provider">
      <label for="elevenlabs">Use ElevenLabs</label>
      ${enabled && !problem && !editing && html`<button class="link" disabled=${busy || !ready}
        title=${ready ? "Play a short sample using your ElevenLabs key" : "Finish your current conversation first"}
        onClick=${() => act("previewVoice")}>Test voice</button>`}
      ${hasKey && !editing && html`<button class="link" disabled=${busy} onClick=${() => edit(voiceId)}>Edit</button>`}
      <input id="elevenlabs" type="checkbox" role="switch" aria-label="Use ElevenLabs" checked=${!!on}
        disabled=${busy || !status} onChange=${toggle} />
    </div>
    ${(error || problem) && html`<div class="provider-error" role="alert">
      <span>${error || problem} ${problem && "Using local voices."}</span>
      ${problem && hasKey && enabled && !editing && html`<button class="link" disabled=${busy}
        onClick=${() => save({ enabled: true, apiKey: null, voiceId })}>Retry</button>`}
    </div>`}
    ${enabled && hasKey && !editing && html`
      ${choose("ElevenLabs model", "model", speechModels)}
      ${choose("Audio format", "format", speechFormats)}
      <p class="playback-note">Flash usually responds faster and uses fewer credits.</p>`}
    ${editing && html`<form class="credentials" onSubmit=${submit} autocomplete="off">
      <p>All bots send the text they speak to ElevenLabs. Your API key is stored in ${isMac ? "Keychain" : "Windows Credential Manager"}.</p>
      <label class="entry">API key
        <input ref=${key} type="password" autocomplete="off" disabled=${busy} spellcheck="false" required=${!hasKey}
          placeholder=${hasKey ? "Saved securely · type to replace" : "Enter your ElevenLabs API key"}
          onInput=${(event) => setHasInput(!!event.target.value.trim())} />
      </label>
      <label class="entry">Voice ID
        <input value=${voice} autocomplete="off" autocapitalize="off" spellcheck="false" required disabled=${busy}
          placeholder="Paste a voice ID from ElevenLabs" onInput=${(event) => setVoice(event.target.value)} />
      </label>
      <div>
        ${hasKey && html`<button type="button" class="link danger" disabled=${busy} onClick=${() => setForget(true)}>Forget key…</button>`}
        <button type="button" class="link" disabled=${busy} onClick=${() => edit(null)}>Cancel</button>
        <button class="primary" disabled=${busy || (!hasInput && !hasKey) || !voice.trim()}>
          ${busy ? "Saving…" : !hasKey ? "Save & enable" : "Save changes"}
        </button>
      </div>
    </form>`}
    ${forget && html`<${Dialog} label="Forget ElevenLabs key?" role="alertdialog" onClose=${() => setForget(false)}>
      <div class="alert">
        <h4>Forget ElevenLabs key?</h4>
        <p>Remove the API key and voice ID from this computer. All bots will use their local voices.</p>
        <button class="push large danger" onClick=${() => { setForget(false); save(null); }}>Forget key</button>
        <button class="push large" autofocus onClick=${() => setForget(false)}>Cancel</button>
      </div>
    </${Dialog}>`}`;
}

const notionModes = { selected: "Selected pages", whole: "Whole Notion" };

function Notion({ bot }) {
  const [status, setStatus] = useState(null), [mode, setMode] = useState("selected");
  const [busy, setBusy] = useState(true), [error, setError] = useState("");
  const [forgetting, setForgetting] = useState(false);
  const token = useRef();
  const update = async (next) => {
    setBusy(true);
    setError("");
    try {
      const result = next ? notionConnect(bot.id, next, token.current?.value.trim() || null) : notionStatus(bot.id);
      if (token.current) token.current.value = "";
      setStatus(await result);
    } catch (reason) {
      if (next === "off") setStatus(null);
      setError(typeof reason === "string" ? reason : "Couldn’t update Notion access.");
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { update(); }, [bot.id]);
  const submit = (event) => {
    event.preventDefault();
    if (!busy) update(mode);
  };
  const connected = status && status !== "off";
  return html`
    <${Section} icon="key" suffix=${` for ${bot.name}`}>
      <div class="row provider">
        <span>Access</span>
        <span class=${connected ? "connected" : "value"} aria-live="polite">${connected && html`<${Icon} name="done" size=${13} />`}${connected ? notionModes[status] : status === "off" ? "Off" : busy ? "Checking access…" : "Access unknown"}</span>
        ${connected && html`<button class="link" disabled=${busy} onClick=${() => update("off")}>${busy ? "Disconnecting…" : "Disconnect"}</button>`}
        ${!status && !busy && html`<button class="link" onClick=${() => update()}>Retry</button>`}
      </div>
      <p class="row about">Try “Find the launch plan in Notion” in chat or by voice. This bot uses its provider to plan requests. GucciBot displays results locally for Codex and Gemini. Claude Code summarizes results with tools disabled.</p>
      ${status && html`<p class="row about">${(connected ? status : mode) === "selected" ? "Selected pages and their subpages are read-only." : "You approve each change in chat before this bot writes to Notion."}</p>`}
      <p class="row about">This connection isn’t a sandbox. Commands, T3 threads, external agents and other bots can independently access or relay data, including through shared history.</p>
      ${status === "off" && html`
        <${Choice} label="Connect to" value=${mode} shown=${notionModes[mode]} disabled=${busy}
          onChange=${(value) => { setError(""); setMode(value); }}>
          ${Object.entries(notionModes).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
        </${Choice}>
        <form class="credentials" autocomplete="off" onSubmit=${submit}>
          ${mode === "selected" ? html`
            <p>Create a read-only internal integration in Notion. Share only the pages this bot should read. Access includes all their subpages.</p>
            <label class="entry">Integration token
              <input ref=${token} type="password" autocomplete="off" spellcheck="false" required disabled=${busy}
                placeholder="Paste your Notion token" />
            </label>` : html`
            <p>Sign in with Notion via OAuth. This bot can request anything you can access in the workspace, including Notion Calendar where available.</p>`}
          <div><button class="primary" disabled=${busy}>${busy ? "Connecting…" : mode === "selected" ? "Connect" : "Sign in with Notion"}</button></div>
        </form>`}
      ${error && html`<div class="provider-error" role="alert">
        <span>${error}</span>
        ${!status && !busy && html`<button class="link danger" onClick=${() => setForgetting(true)}>Forget connection…</button>`}
      </div>`}
      ${forgetting && html`<${Dialog} label="Forget Notion connection?" role="alertdialog" onClose=${() => setForgetting(false)}>
        <div class="alert">
          <h4>Forget Notion connection?</h4>
          <p>This removes ${bot.name}’s saved connection on this computer. You’ll need to reconnect. Check Notion for any unconfirmed changes before retrying.</p>
          <button class="push large danger" onClick=${() => { setForgetting(false); update("off"); }}>Forget</button>
          <button class="push large" autofocus onClick=${() => setForgetting(false)}>Cancel</button>
        </div>
      </${Dialog}>`}
    </${Section}>`;
}

/** How many replies a bot wrote, such as "12 to you, 5 to other bots". */
const written = ({ user, bots }) => [user && `${user} to you`, bots && `${bots} to other bots`].filter(Boolean).join(", ") || "None";

function Profile({ view, bot, speech, onClose }) {
  const [name, setName] = useState(bot.name), [job, setJob] = useState(bot.job);
  const [bundleCopied, setBundleCopied] = useState(false), copiedTimer = useRef();
  useEffect(() => setName(bot.name), [bot.name]);
  useEffect(() => setJob(bot.job), [bot.job]);
  useEffect(() => () => clearTimeout(copiedTimer.current), []);
  const rename = () => {
    if (!name.trim()) setName(bot.name);
    else if (name !== bot.name) act("rename", { id: bot.id, name });
  };
  const changeJob = () => job.trim() !== bot.job && act("changeJob", { id: bot.id, job });
  const exportBundle = () => {
    act("exportBundle", { id: bot.id });
    setBundleCopied(true);
    clearTimeout(copiedTimer.current);
    copiedTimer.current = setTimeout(() => setBundleCopied(false), 2500);
  };
  const onEnter = (save) => (event) => {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    save();
  };
  const voiceLabel = speech?.enabled ? "Local voice" : "Voice";
  const environments = view.environments ?? [];
  const homeEnv = bot.home ? environments.find((it) => it.id === bot.home) : null;
  const homeShown = !bot.home ? "This machine" : (homeEnv?.name ?? bot.home);
  return html`<fieldset disabled=${!view.isUsable}>
    <div class="settings-column">
      <${Section} icon="robot">
        <div class="row profile">
          <${Portrait} bot=${bot} size=${88} still lit />
          ${bot.icon == null ? html`
            <${Appearance} bot=${bot} onChange=${(appearance) => act("chooseAppearance", { id: bot.id, appearance })} />`
            : html`<button class="push" onClick=${() => act("useOriginalIcon")}>Use a built-in icon</button>`}
        </div>
        <div class="row"><span>${bot.icon == null ? "Custom image" : "Custom image in use"}</span>
          <button class="push" onClick=${() => pickIcon(bot.id)}><${Icon} name="photo" size=${11} />${bot.icon == null ? "Upload image…" : "Change image…"}</button>
        </div>
        <${Field} label="Name" value=${name} onInput=${setName} onBlur=${rename} onKeyDown=${onEnter(rename)} />
        <${Field} label="What it does" value=${job} onInput=${setJob} lines=${10} placeholder="Anything" onBlur=${changeJob} onKeyDown=${onEnter(changeJob)} />
        <${Row} label="Bot bundle">
          <div class="bundle-export">
            ${bundleCopied && html`<small class="connected" role="status"><${Icon} name="check" size=${11} />Copied bundle JSON</small>`}
            <button type="button" class="push" onClick=${exportBundle}>Export bundle</button>
          </div>
        </${Row}>
      </${Section}>
      <${SkillConnections} onClose=${onClose} key=${bot.id} bot=${bot} runner=${view.agents?.runner} team=${view.groups.some((group) => group.id === bot.group && group.isTeam)} />
      <${Notebook} key=${`notes ${bot.id}`} bot=${bot} />
      <${Section} icon="brain">
        ${view.models.length === 0 ? html`<${Row} label="Brain"><span class="value">No models available</span></${Row}>` : html`
          <${Row} label="Brain">
            <${SearchChoice} label="Brain" value=${view.model} onChange=${(id) => act("chooseModel", { id })}
              items=${view.models.map(({ id, name, provider }) => ({ value: id, label: name, detail: provider }))} />
          </${Row}>`}
        ${view.models.length > 0 && html`<${Choice} label="Reasoning" value=${bot.reasoning ?? ""}
          shown=${({ low: "Low", medium: "Medium", high: "High", xhigh: "Extra High" })[bot.reasoning] ?? "Default"}
          onChange=${(reasoning) => act("chooseReasoning", { reasoning: reasoning || null })}>
          <option value="">Default</option>
          <option value="low">Low</option>
          <option value="medium">Medium</option>
          <option value="high">High</option>
          <option value="xhigh">Extra High</option>
        </${Choice}>`}
        ${view.voices.length === 0 ? html`<${Row} label="Local voice"><span class="value">No voices available</span></${Row}>` : html`
          <${Row} label=${voiceLabel}>
            <${SearchChoice} label=${voiceLabel} value=${bot.voice} onChange=${(name) => act("chooseVoice", { name })}
              items=${view.voices.map((name) => ({ value: name, label: name }))} />
          </${Row}>`}
        <${SpeechSpeed} speed=${bot.speed} defaultSpeed=${view.speed} onChange=${(speed) => act("chooseBotSpeed", { speed })} />
        <${Choice} label="Home environment" value=${bot.home ?? ""} shown=${homeShown}
          onChange=${(environment) => act("setBotHome", { bot: bot.id, environment: environment || null })}>
          <option value="">This machine</option>
          ${environments.map((env) => html`<option value=${env.id}>${env.name}${env.online ? "" : " (offline)"}</option>`)}
          ${bot.home && !homeEnv && html`<option value=${bot.home}>${bot.home}</option>`}
        </${Choice}>
        ${speech?.enabled && !speech.problem && html`<p class="row about">ElevenLabs is on for all bots. This voice is used as a fallback.</p>`}
      </${Section}>
      <${Replies} bot=${bot} />
      <${Section} icon="folder">
        <div class="row">
          <span>Attached folders</span>
          <button class="push" disabled=${(bot.folders ?? []).length >= 32} onClick=${() => pickBotFolder(bot.id)}><${Icon} name="plus" size=${11} />Add folder…</button>
        </div>
        ${(bot.folders ?? []).length === 0
          ? html`<p class="row about">Attach repo or project folders so this bot can work in them under Workspace-only access.</p>`
          : bot.folders.map((folder) => html`<div class="row bot-folder" key=${folder}>
              <${Icon} name="folder" size=${12} />
              <span class="bot-folder-path" title=${folder}><${Middle} text=${folder} /></span>
              <button class="link" onClick=${() => act("removeBotFolder", { id: bot.id, folder })}>Remove</button>
            </div>`)}
      </${Section}>
      <${Notion} bot=${bot} />
    </div>
  </fieldset>`;
}

function Notebook({ bot }) {
  const [notes, setNotes] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const refresh = async () => {
    setBusy(true);
    setError("");
    try {
      setNotes(await botNotes(bot.id));
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "Couldn’t load notes.");
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { refresh(); }, [bot.id]);
  const remove = async (note) => {
    setBusy(true);
    setError("");
    try {
      await act("removeNote", { bot: bot.id, note: note.id });
      setNotes(await botNotes(bot.id));
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "Couldn’t delete note.");
    } finally {
      setBusy(false);
    }
  };
  return html`
    <${Section} icon="book">
      ${error && html`<div class="row trouble" role="alert"><span>${error}</span><button type="button" class="link" onClick=${refresh}>Retry</button></div>`}
      ${notes === null && busy && html`<p class="row about" role="status">Loading notes…</p>`}
      ${notes?.length === 0 && !error && html`<p class="row about">No notes yet. ${bot.name} can keep durable notes here across chats and rounds.</p>`}
      ${notes?.length > 0 && html`<div class="bot-notes">
        ${notes.map((note) => html`<div class="row bot-note" key=${note.id}>
          <div class="bot-note-copy">
            ${note.topic && html`<strong class="bot-note-topic">${note.topic}</strong>`}
            <span class="bot-note-text">${note.text}</span>
          </div>
          <button type="button" class="tool" aria-label=${`Delete note: ${note.topic || note.text}`} title="Delete" disabled=${busy} onClick=${() => remove(note)}><${Icon} name="trash" size=${12} /></button>
        </div>`)}
      </div>`}
    </${Section}>`;
}

const Replies = ({ bot }) => html`
  <${Section} icon="chat">
    <${Row} label="Today"><span class="value">${written(bot.replies.today)}</span></${Row}>
    <${Row} label="Last 30 days"><span class="value">${written(bot.replies.month)}</span></${Row}>
    <p class="row about">Each reply counts toward the plan that runs this bot, also those to other bots. Only what GucciBot asked for on this computer is counted.</p>
  </${Section}>`;

/** Shows the hotkey. Click it, then press the new one. Escape or clicking again keeps the old one. */
function Recorder({ keys }) {
  const [isRecording, setRecording] = useState(false), button = useRef();
  useEffect(() => {
    if (!isRecording) return;
    let isDone = false;
    act("pauseHotkey");
    const finish = (keys = null) => {
      if (isDone) return;
      isDone = true;
      setRecording(false);
      act("chooseShortcut", { keys });
    };
    const press = (event) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.code === "Escape") return finish();
      const keys = shortcut(event);
      if (keys) finish(keys);
    };
    const leave = () => finish();
    const click = (event) => {
      if (!button.current.contains(event.target)) return;
      event.preventDefault();
      event.stopPropagation();
      finish();
    };
    addEventListener("keydown", press, true);
    addEventListener("click", click, true);
    addEventListener("blur", leave);
    return () => {
      removeEventListener("keydown", press, true);
      removeEventListener("click", click, true);
      removeEventListener("blur", leave);
      finish();
    };
  }, [isRecording]);
  return html`<button class="recorder" data-recording=${isRecording ? "" : null} ref=${button} title=${`Click, then press a key with ${isMac ? "⌃, ⌥ or ⌘" : "Ctrl, Alt or Win"}`}
    aria-label=${isRecording ? "Press the new hotkey" : `Hotkey, ${keys.join(" ")}. Click to change.`} onClick=${() => setRecording(true)}>
    ${isRecording ? "Press keys…" : html`<${HotkeyLabel} keys=${keys} />`}
  </button>`;
}

/** Nothing for keys you'd hit while typing: anything but a function key needs Control, Alt or Super. */
function shortcut(event) {
  const held = [["Control", event.ctrlKey], ["Alt", event.altKey], ["Shift", event.shiftKey], ["Super", event.metaKey]].filter((it) => it[1]).map((it) => it[0]);
  const isFunction = /^F([1-9]|1\d|20)$/.test(event.code);
  if (!event.code || event.repeat || /^(Control|Alt|Shift|Meta|CapsLock|Fn)/.test(event.code)) return null;
  return isFunction || held.some((it) => it !== "Shift") ? [...held, event.code].join("+") : null;
}
