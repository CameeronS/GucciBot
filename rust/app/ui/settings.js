// The settings window: how the app listens and connects, and the current bot's profile.
import { html, useEffect, useRef, useState } from "./preact.js";
import { act, copy, openMicrophoneSettings, pickIcon, showMicrophoneModes, start, useVersion } from "./app.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { Choice, Field, HotkeyLabel, isMac, microphoneHelp, Notice, WindowButtons } from "./parts.js";

const codeCommand = "t3 auth pairing create --ttl 5m";
const pauses = { short: "Short pause", normal: "Normal pause", long: "Long pause" };

function Settings({ view, open }) {
  const version = useVersion();
  const [page, setPage] = useState(open === "profile" ? "bot" : "general");
  const bot = view.bots.find((it) => it.id === view.current);
  const tab = (id, name) => html`<label><input type="radio" name="page" checked=${page === id} onChange=${() => setPage(id)} /><span>${name}</span></label>`;
  return html`
    <div class="settings form">
      <header data-tauri-drag-region><${WindowButtons} canResize=${false} /></header>
      <div class="tabs" role="radiogroup" aria-label="Settings">${tab("general", "General")}${tab("bot", "Bot Profile")}</div>
      ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
      <div class="scroll">${page === "general" ? html`<${General} view=${view} version=${version} />` : html`<${Profile} key=${bot.id} view=${view} bot=${bot} />`}</div>
    </div>`;
}

const Row = ({ label, title, children }) => html`<div class="row" title=${title}><span>${label}</span>${children}</div>`;
const Switch = ({ label, isOn, onChange }) => html`
  <label class="row"><span>${label}</span><input type="checkbox" role="switch" checked=${isOn} onChange=${(event) => onChange(event.target.checked)} /></label>`;

const General = ({ view, version }) => html`
  <h5>Voice</h5>
  <section>
    ${view.hasMicrophone ? html`<${Row} label="Hold to talk"><${Recorder} keys=${view.shortcut} /></${Row}>` : html`
      <${Row} label="Microphone off"><button class="push" title=${microphoneHelp} onClick=${openMicrophoneSettings}><${Icon} name="micOff" size=${12} />Microphone Settings…</button></${Row}>
      <div class="row about">${microphoneHelp}</div>`}
    <${Choice} label="Reply after" value=${view.pause} shown=${pauses[view.pause]} onChange=${(pause) => act("choosePause", { pause })}>
      ${Object.entries(pauses).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
    </${Choice}>
    <${Switch} label="Announce thread updates" isOn=${view.speaksUp} onChange=${(on) => act("speakUp", { on })} />
    ${isMac && view.isHandsFree && !view.isMuted && html`
      <${Row} label="Voice isolation" title="Choose Voice Isolation to filter out nearby voices and TV audio."><button class="push" onClick=${showMicrophoneModes}>Microphone Mode…</button></${Row}>`}
  </section>
  <h5>T3 Code</h5>
  <section>
    <${Row} label="Direct connection">${view.isConnected
      ? html`<span class="connected"><${Icon} name="done" size=${13} />Connected</span>`
      : html`<button class="push" disabled=${!view.isUsable || view.isConnecting} onClick=${() => act("connect")}>${view.isConnecting ? "Waiting…" : "Connect…"}</button>`}</${Row}>
    ${view.isConnecting ? html`
      <div class="row about"><span>Run this command in Terminal. Paste the code in the browser and choose <b>Full access</b>.</span></div>
      <div class="row"><code>${codeCommand}</code><button class="push" onClick=${() => copy(codeCommand)}>Copy</button></div>`
      : !view.isConnected && html`<div class="row about">Connect for image attachments, faster replies and access to linked\u00a0machines.</div>`}
  </section>
  <h5>App</h5>
  <section>
    ${version && html`<${Row} label="T3Bot version"><span class="selectable">${version}</span></${Row}>`}
    <${Switch} label=${isMac ? "Show in menu bar" : "Show in system tray"} isOn=${view.showsInTray} onChange=${(on) => act("showInTray", { on })} />
  </section>`;

function Profile({ view, bot }) {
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
    <section>
      <div class="row profile">
        <${Face} bot=${bot} mood=${view.mood} size=${66} live />
        <div>
          <h3>${bot.name}</h3>
          <button class="push" onClick=${() => pickIcon(bot.id)}>Choose Icon…</button>
          ${bot.icon != null && html`<button class="push" onClick=${() => act("useOriginalIcon")}>Use Original</button>`}
        </div>
      </div>
      <${Field} label="Name" value=${name} onInput=${setName} onBlur=${rename} onKeyDown=${onEnter(rename)} />
      <${Field} label="What it does" value=${job} onInput=${setJob} lines=${4} placeholder="Anything" onBlur=${changeJob} onKeyDown=${onEnter(changeJob)} />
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
        <${Choice} label="Voice" value=${bot.voice} shown=${bot.voice} onChange=${(name) => act("chooseVoice", { name })}>
          ${view.voices.map((it) => html`<option value=${it}>${it}</option>`)}
        </${Choice}>`}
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

start(Settings);
