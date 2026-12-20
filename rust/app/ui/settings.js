import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, copy, notionConnect, notionStatus, openMicrophoneSettings, pickIcon, saveElevenLabs, showLogs, showMicrophoneModes, useVersion } from "./app.js";
import { Appearance, Face } from "./face.js";
import { Icon } from "./icons.js";
import { Gmail } from "./mail.js";
import { Choice, Dialog, Field, HotkeyLabel, isDirect, isMac, microphoneHelp, Notice } from "./parts.js";
import { VaultSettings } from "./vault.js";

const codeCommand = "t3 auth pairing create --ttl 5m";
const pauses = { short: "Short pause", normal: "Normal pause", long: "Long pause" };
const themes = { system: "System", light: "Light", dark: "Dark" };
const runners = { t3Code: "T3 Code", claude: "Claude Code", codex: "Codex" };
/** What bots may do on this computer without asking, and what that means. The check is a model's, so never a promise. */
const computers = {
  askEveryTime: ["Ask every time", "Bots ask before every command, showing the exact command, unless an Always allow or Allow automatically rule covers it."],
  alwaysAllow: ["Always allow", "A quick model check lets routine commands through and asks about the rest. Ask first rules still ask. It’s a judgment, not a guarantee."],
  neverAllow: ["Never allow", "Bots can’t run commands or change files on this computer."],
};
/** The speeds the app offers, as multiples of a voice's own pace. */
const speeds = [0.7, 0.85, 1, 1.15, 1.3, 1.5];
const speedName = (speed) => (speed === 1 ? "Normal" : `${speed}×`);
const speedOptions = () => speeds.map((it) => html`<option value=${it}>${speedName(it)}</option>`);
const alerts = { on: "On", quiet: "Badges only", off: "Off" };
const speechModels = {
  eleven_flash_v2_5: "Flash v2.5 · Fast",
  eleven_multilingual_v2: "Multilingual v2 · Natural",
  eleven_v3: "Eleven v3 · Expressive",
};
const speechFormats = { mp3: "44.1 kHz · MP3", pcm: "24 kHz · PCM" };

export function Settings({ view, open, speech, onClose }) {
  const version = useVersion(), heading = useRef();
  useLayoutEffect(() => heading.current.focus({ preventScroll: true }), []);
  const [page, setPage] = useState(open === "profile" ? "bot" : open === "vault" ? "vault" : "general");
  const bot = view.bots.find((it) => it.id === view.current);
  const tab = (id, name) => html`<label><input type="radio" name="page" checked=${page === id} onChange=${() => setPage(id)} /><span>${name}</span></label>`;
  return html`
    <div class="settings form">
      <div class="settings-head">
        <h2 tabindex="-1" ref=${heading}>Settings</h2>
        <div class="tabs" role="radiogroup" aria-label="Settings">${tab("general", "General")}${tab("bot", "Bot Profile")}${tab("vault", "Vault")}</div>
        <button class="tool" aria-label="Close Settings" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
      </div>
      ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
      <div class="scroll" key=${page}><div class="preferences-page">${page === "general" ? html`<${General} view=${view} version=${version} speech=${speech} />`
        : page === "vault" ? html`<${VaultSettings} />` : html`<${Profile} key=${bot.id} view=${view} bot=${bot} speech=${speech} />`}</div></div>
    </div>`;
}

const Row = ({ label, title, children }) => html`<div class="row" title=${title}><span>${label}</span>${children}</div>`;
const Switch = ({ label, isOn, onChange }) => html`
  <label class="row"><span>${label}</span><input type="checkbox" role="switch" checked=${isOn} onChange=${(event) => onChange(event.target.checked)} /></label>`;

const General = ({ view, version, speech }) => html`
  <h5>Voice</h5>
  <section>
    ${view.hasMicrophone ? html`<${Row} label="Hold to talk"><${Recorder} keys=${view.shortcut} /></${Row}>
      <div class="row about">Tap twice to talk without holding. Tap again to send, or press Esc to cancel.</div>
      <${Switch} label="Keep microphone ready" isOn=${view.keepsReady} onChange=${(on) => act("keepReady", { on })} />
      <div class="row about">Starts at once and catches your first word. Your computer shows the microphone as in use.</div>` : html`
      <${Row} label="Microphone off"><button class="push" title=${microphoneHelp} onClick=${openMicrophoneSettings}><${Icon} name="micOff" size=${12} />Microphone Settings…</button></${Row}>
      <div class="row about">${microphoneHelp}</div>`}
    <${Choice} label="Reply after" value=${view.pause} shown=${pauses[view.pause]} onChange=${(pause) => act("choosePause", { pause })}>
      ${Object.entries(pauses).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
    </${Choice}>
    <${Choice} label="Speech speed" value=${view.speed} shown=${speedName(view.speed)} onChange=${(speed) => act("chooseSpeed", { speed: Number(speed) })}>
      ${speedOptions()}
    </${Choice}>
    <${Switch} label="Announce thread updates in calls" isOn=${view.speaksUp} onChange=${(on) => act("speakUp", { on })} />
    <${Choice} label="Bot alerts" value=${view.alerts} shown=${alerts[view.alerts]} onChange=${(alerts) => act("chooseAlerts", { alerts })}>
      ${Object.entries(alerts).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
    </${Choice}>
    ${isMac && view.isHandsFree && !view.isMuted && html`
      <${Row} label="Voice isolation" title="Choose Voice Isolation to filter out nearby voices and TV audio."><button class="push" onClick=${showMicrophoneModes}>Microphone Mode…</button></${Row}>`}
    <${ElevenLabs} status=${speech} ready=${view.phase.is === "ready"} />
  </section>
  ${view.agents && html`
    <h5>Bots</h5>
    <section>
      <${Choice} label="Run bots with" value=${view.agents.runner} shown=${runners[view.agents.runner]}
        disabled=${view.phase.is === "loading"} onChange=${(runner) => act("runWith", { runner })}>
        ${Object.entries(runners).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
      </${Choice}>
      ${view.agents.switchBlocked && html`<div class="row about" role="alert">A bot is still busy. Let it finish or stop it, then choose the runner again.</div>`}
      ${isDirect(view) && html`<${Direct} agents=${view.agents} />`}
    </section>
    <h5>Computer</h5>
    <section>
      <${Choice} label="Commands and actions" value=${view.agents.computer} shown=${computers[view.agents.computer][0]}
        onChange=${(computer) => act("chooseComputer", { computer })}>
        ${Object.entries(computers).map(([id, [name]]) => html`<option value=${id}>${name}</option>`)}
      </${Choice}>
      <div class="row about">${computers[view.agents.computer][1]}</div>
      <div class="row about">Applies when bots run with Claude Code or Codex. With T3 Code, T3 Code asks.</div>
    </section>`}
  ${view.mail && html`<${Gmail} mail=${view.mail} />`}
  <h5>T3 Code</h5>
  <section>
    <${Row} label="Direct connection">${view.isConnected
      ? html`<span class="connected"><${Icon} name="done" size=${13} />Connected</span>`
      : html`<button class="push" disabled=${!view.isUsable || view.isConnecting} onClick=${() => act("connect")}>${view.isConnecting ? "Waiting…" : "Connect…"}</button>`}</${Row}>
    ${view.isConnecting ? html`
      <div class="row about"><span>Run this command in Terminal. Paste the code in the browser and choose <b>Full access</b>.</span></div>
      <div class="row"><code>${codeCommand}</code><button class="push" onClick=${() => copy(codeCommand)}>Copy</button></div>`
      : !view.isConnected && html`<div class="row about">${isDirect(view)
        ? "Connect so your bots can see and start\u00a0threads."
        : "Connect for image attachments, faster replies and access to linked\u00a0machines."}</div>`}
  </section>
  <h5>App</h5>
  <section>
    ${view.canLaunchAtLogin && html`<${Switch} label="Launch GucciBot at login" isOn=${view.launchAtLogin} onChange=${(enabled) => act("launchAtLogin", { enabled })} />`}
    <${Choice} label="Appearance" value=${view.theme} shown=${themes[view.theme]} onChange=${(theme) => act("chooseTheme", { theme })}>
      ${Object.entries(themes).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
    </${Choice}>
    ${version && html`<${Row} label="GucciBot version"><span class="selectable">${version}</span></${Row}>`}
    <${Row} label="Logs" title="What GucciBot wrote down about errors and why it closed. Your messages aren’t in it."><button class="push" onClick=${showLogs}>${isMac ? "Show in Finder" : "Open folder"}</button></${Row}>
    <${Switch} label=${isMac ? "Show in menu bar" : "Show in system tray"} isOn=${view.showsInTray} onChange=${(on) => act("showInTray", { on })} />
  </section>`;

/** The agent that was found, or why there's none. */
const Direct = ({ agents }) => html`
  ${agents.problem ? html`
    <div class="row trouble" role="alert"><span>${agents.problem}</span><button class="push" onClick=${() => act("checkAgents")}>Try again</button></div>`
    : html`<${Row} label="Agent">${agents.found
      ? html`<span class="connected selectable"><${Icon} name="done" size=${13} />${agents.found}</span>`
      : html`<span class="looking" role="status">Looking for ${runners[agents.runner]}…</span>`}</${Row}>`}
  <div class="row about">Only the bots themselves. The threads they start still run in T3\u00a0Code.${agents.runner === "codex" && " With Codex, bots can’t run commands\u00a0themselves."}</div>`;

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
  const token = useRef();
  const update = async (next) => {
    setBusy(true);
    setError("");
    try {
      const result = next ? notionConnect(bot.id, next, token.current?.value.trim() || null) : notionStatus(bot.id);
      if (token.current) token.current.value = "";
      setStatus(await result);
    } catch (reason) {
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
    <h5>Notion for ${bot.name}</h5>
    <section>
      <div class="row provider">
        <span aria-live="polite">${connected ? notionModes[status] : status === "off" ? "Off" : busy ? "Checking access…" : "Access unknown"}</span>
        ${connected && html`<button class="link" disabled=${busy} onClick=${() => update("off")}>${busy ? "Disconnecting…" : "Disconnect"}</button>`}
        ${!status && !busy && html`<button class="link" onClick=${() => update()}>Retry</button>`}
      </div>
      ${connected && html`<p class="row about">Type “/notion find …” in chat. You approve each request. Results appear separately and aren’t sent back to the model.</p>`}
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
          <p>You approve each Notion request for this bot.</p>
          <div><button class="primary" disabled=${busy}>${busy ? "Connecting…" : mode === "selected" ? "Connect" : "Sign in with Notion"}</button></div>
        </form>`}
      ${error && html`<p class="provider-error" role="alert">${error}</p>`}
    </section>`;
}

/** How many replies a bot wrote, such as "12 to you, 5 to other bots". */
const written = ({ user, bots }) => [user && `${user} to you`, bots && `${bots} to other bots`].filter(Boolean).join(", ") || "None";

function Profile({ view, bot, speech }) {
  const [name, setName] = useState(bot.name), [job, setJob] = useState(bot.job);
  useEffect(() => setName(bot.name), [bot.name]);
  useEffect(() => setJob(bot.job), [bot.job]);
  const rename = () => {
    if (!name.trim()) setName(bot.name);
    else if (name !== bot.name) act("rename", { id: bot.id, name });
  };
  const changeJob = () => job.trim() !== bot.job && act("changeJob", { id: bot.id, job });
  const onEnter = (save) => (event) => {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    save();
  };
  const providers = [...new Set(view.models.map((it) => it.provider))];
  return html`<fieldset disabled=${!view.isUsable}>
    <h5>Bot icon</h5>
    <section>
      <div class="row profile">
        <${Face} bot=${bot} mood=${view.mood} size=${70} live />
        ${bot.icon == null ? html`
          <${Appearance} bot=${bot} onChange=${(appearance) => act("chooseAppearance", { id: bot.id, appearance })} />`
          : html`<button class="push" onClick=${() => act("useOriginalIcon")}>Use a built-in icon</button>`}
      </div>
      <div class="row photo"><span>${bot.icon == null ? "Custom image" : "Custom image in use"}</span>
        <button class="link" onClick=${() => pickIcon(bot.id)}>${bot.icon == null ? "Upload image…" : "Change image…"}</button>
      </div>
    </section>
    <h5>Profile</h5>
    <section>
      <${Field} label="Name" value=${name} onInput=${setName} onBlur=${rename} onKeyDown=${onEnter(rename)} />
      <${Field} label="What it does" value=${job} onInput=${setJob} lines=${10} placeholder="Anything" onBlur=${changeJob} onKeyDown=${onEnter(changeJob)} />
    </section>
    <h5>Brain and voice</h5>
    <section>
      ${view.models.length > 0 && html`
        <${Choice} label="Brain" value=${view.model} shown=${view.models.find((it) => it.id === view.model)?.name} onChange=${(id) => act("chooseModel", { id })}>
          ${providers.map((provider) => html`<optgroup label=${provider}>
            ${view.models.filter((it) => it.provider === provider).map((it) => html`<option value=${it.id}>${it.name}</option>`)}
          </optgroup>`)}
        </${Choice}>`}
      ${view.voices.length > 0 && html`
        <${Choice} label=${speech?.enabled ? "Local voice" : "Voice"} value=${bot.voice} shown=${bot.voice} onChange=${(name) => act("chooseVoice", { name })}>
          ${view.voices.map((it) => html`<option value=${it}>${it}</option>`)}
        </${Choice}>`}
      <${Choice} label="Speech speed" value=${bot.speed ?? ""} shown=${bot.speed == null ? `Default (${speedName(view.speed)})` : speedName(bot.speed)}
        onChange=${(speed) => act("chooseBotSpeed", { speed: speed === "" ? null : Number(speed) })}>
        <option value="">Default (${speedName(view.speed)})</option>
        ${speedOptions()}
      </${Choice}>
      ${speech?.enabled && !speech.problem && html`<p class="row about">ElevenLabs is on for all bots. This voice is used as a fallback.</p>`}
    </section>
    <${Notion} bot=${bot} />
    <h5>Replies</h5>
    <section>
      <${Row} label="Today"><span>${written(bot.replies.today)}</span></${Row}>
      <${Row} label="Last 30 days"><span>${written(bot.replies.month)}</span></${Row}>
      <p class="row about">Each reply counts toward the plan that runs this bot, also those to other bots. Only what GucciBot asked for on this computer is counted.</p>
    </section>
  </fieldset>`;
}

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
  return html`<button class="recorder" ref=${button} title=${`Click, then press a key with ${isMac ? "⌃, ⌥ or ⌘" : "Ctrl, Alt or Win"}`}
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
