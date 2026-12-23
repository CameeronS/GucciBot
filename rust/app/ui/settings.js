import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, botNotes, openMicrophoneSettings, pickBotFolder, otherHome, pickIcon, showLogs, showMicrophoneModes, tryAct, usePlace, useUpdate, useVersion } from "./app.js";
import { Appearance, Face, faceColor, Portrait, spectrum, Swatches } from "./face.js";
import { Asks } from "./account.js";
import { AwayLine, DevicesEntry, DevicesPage } from "./homes.js";
import { Icon } from "./icons.js";
import { Choice, ComputerChoice, Failed, Field, Glide, HotkeyLabel, isDirect, isHandheld, isMac, microphoneHelp, Middle, Notice, Row, runners, Switch, Turning, useSend } from "./parts.js";
import { BotPlugins, PluginsEntry, PluginsPage, pluginStatus } from "./plugins.js";
import { SignInButton, SignInHelp, signInOf } from "./providers.js";
import { SkillConnections } from "./skill-connections.js";
import { SearchChoice } from "./search-choice.js";
import { VaultSettings } from "./vault.js";
import { Rules } from "./rules.js";
import { Rounds } from "./rounds.js";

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

const groups = {
  mic: "Voice input", voice: "Speech", bell: "Notifications", monitor: "Bots & computer", smartphone: "Devices", plug: "Plugins", palette: "App",
  robot: "Identity", book: "Notebook", brain: "Brain & voice", chat: "Replies", folder: "Workspace", apps: "Skills",
};

const Section = ({ icon, children, ...more }) => html`
  <section ...${more}>
    <h3 id=${`settings-${icon}`} tabindex="-1"><${Icon} name=${icon} size=${13} />${groups[icon]}</h3>
    <div class="settings-card">${children}<${Failed} /></div>
  </section>`;

const sectionsOf = (page, view, homes) => page === "profile" ? ["robot", "apps", "book", "brain", "chat", "folder", "plug"]
  : [!view.onlyShows && "mic", "voice", "bell", view.agents && "monitor", homes && "smartphone", "plug", "palette"].filter(Boolean);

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

/** `plugins` is what the pages about them get: `app`, which one is `open`, and how to open one or its setup. `away` is
 * the computer the bots live on while it can't be reached. Then only what's about this one can change. */
export function Settings({ view, homes, away, chat, bot, page, setPage, suspended, plugins, open, onClose }) {
  const isAway = !!away?.isShown, version = useVersion(), heading = useRef(), pane = useRef();
  const [rule, setRule] = useState("");
  const app = page === "settings", ownPage = { plugins: "Plugins", devices: "Devices" }[page];
  const settings = page !== "rules" && page !== "rounds";
  const activeBot = chat.caller || bot;
  const team = view.groups.some((group) => group.id === activeBot.group && group.isTeam);
  const target = settings ? activeBot : bot;
  const sections = sectionsOf(page, view, homes), [current, jump] = useSections(pane, app ? sections : []);
  const close = settings ? "Close Settings" : page === "rules" ? "Close Rules" : "Close Rounds";
  useLayoutEffect(() => {
    if (page !== "rules" && !ownPage && !document.activeElement.closest(".settings-tabs, dialog")) heading.current.focus({ preventScroll: true });
  }, [page]);
  const tab = (id, name, icon) => html`
    <label><input type="radio" name="page" value=${id} checked=${page === id} onChange=${() => setPage(id)} /><span><${Icon} name=${icon} size=${12} />${name}</span></label>`;
  return html`
    <aside id=${ownPage ? page : app ? "app-settings" : "bot-panel"} class=${ownPage ? "app-settings settings plugins" : app ? "app-settings settings" : settings ? "bot-panel settings" : "bot-panel"}
      aria-label=${ownPage ? ownPage : app ? "App settings" : "Bot settings"} data-page=${page}>
      ${page !== "devices" && html`<${AwayLine} away=${away} onDevices=${() => setPage("devices")} /><${Asks} homes=${homes} />`}
      <${Failed} />
      ${page === "devices" ? homes && html`<${DevicesPage} homes=${homes} onBack=${() => setPage("settings")} onClose=${onClose} />`
        : ownPage ? html`<fieldset class="reach" role="presentation" disabled=${isAway}><${PluginsPage} ...${plugins} onClose=${onClose} /></fieldset>` : html`<div class="settings-head">
        <h2 tabindex="-1" ref=${heading}>${app ? "App settings" : target.name}</h2>
        ${(app || page === "profile") && html`<${JumpTo} key=${page} sections=${sections} onJump=${jump} />`}
        <button class="tool" aria-label=${close} title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
        ${!app && html`<div class="settings-tabs" role="radiogroup" aria-label="Settings">
          ${tab("profile", "Bot Profile", "robot")}${tab("vault", "Vault", "lock")}
          ${tab("rules", "Rules", "rules")}${tab("rounds", "Rounds", "rounds")}
          <${Glide} to=":checked + span" />
        </div>`}
        ${!app && chat.caller && html`<p class="call-scope">Profile and Vault apply to ${activeBot.name} on the call. Rules and Rounds apply to ${bot.name}.</p>`}
      </div>`}
      ${settings && !ownPage && view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
      ${settings && !ownPage && html`<div class="scroll" key=${page} ref=${pane}><div class="preferences-page">${app ? html`
          <${SectionList} sections=${sections} current=${current} onJump=${jump} />
          <${General} view=${view} homes=${homes} isAway=${isAway} version=${version} plugins=${plugins} onDevices=${() => setPage("devices")} />`
        : page === "vault" ? html`<fieldset class="reach" role="presentation" disabled=${isAway}><${VaultSettings} key=${activeBot.id} bot=${activeBot} agents=${view.agents} team=${team} /></fieldset>`
        : html`<${Profile} onClose=${onClose} key=${activeBot.id} view=${view} bot=${activeBot} plugins=${plugins} />`}</div></div>`}
      <fieldset class="reach" role="presentation" disabled=${isAway}>
      ${(page === "rules" || suspended === "rules") && html`<${Rules} view=${chat} bot=${bot} open=${open}
        suspended=${page !== "rules"} text=${rule} setText=${setRule} />`}
      ${(page === "rounds" || suspended === "rounds") && html`<${Rounds} key=${`${bot.id}:${bot.away}`} view=${chat} bot=${bot} open=${open}
        suspended=${page !== "rounds"} onClose=${onClose} />`}
      </fieldset>
    </aside>`;
}

const Segments = ({ label, options, value, onChange }) => html`
  <${Row} label=${label}>
    <div class="segments" role="radiogroup" aria-label=${label}>
      ${Object.entries(options).map(([id, name]) => html`
        <label><input type="radio" name=${label} value=${id} checked=${value === id} onChange=${() => onChange(id)} /><span>${name}</span></label>`)}
      <${Glide} to=":checked + span" />
    </div>
  </${Row}>`;

const General = ({ view, homes, isAway, version, plugins, onDevices }) => html`
  <div class="settings-column">
    ${!view.onlyShows && html`<${Section} icon="mic">
      ${view.cantTalk && html`<p class="row about">${view.cantTalk} The hotkey works again when you go back to this computer.</p>`}
      ${view.hasMicrophone ? html`
        ${!isHandheld && html`<${Row} label="Hold to talk" help="Tap twice for hands-free talk. Tap again to send or press Esc to cancel.">
          <${Recorder} keys=${view.shortcut} />
        </${Row}>`}
        <${Switch} label="Keep microphone ready" help="Your microphone stays in use so you can speak right away."
          isOn=${view.keepsReady} onChange=${(on) => act("keepReady", { on })} />` : html`
        <${Row} label="Microphone off" help=${microphoneHelp}>
          <button class="push" title=${microphoneHelp} onClick=${openMicrophoneSettings}><${Icon} name="micOff" size=${12} />Microphone Settings…</button>
        </${Row}>`}
      <${Segments} label="Reply after" options=${pauses} value=${view.pause} onChange=${(pause) => act("choosePause", { pause })} />
      ${isMac && view.isHandsFree && !view.isMuted && html`
        <${Row} label="Voice isolation" title="Choose Voice Isolation to filter out nearby voices and TV audio."><button class="push" onClick=${showMicrophoneModes}>Microphone Mode…</button></${Row}>`}
    </${Section}>`}
    <${Section} icon="voice">
      <${SpeechSpeed} speed=${view.speed} onChange=${(speed) => act("chooseSpeed", { speed })} />
      <${LifelikeVoice} ...${plugins} />
    </${Section}>
    <${Section} icon="bell">
      <${Switch} label="Announce thread updates in calls" isOn=${view.speaksUp} onChange=${(on) => act("speakUp", { on })} />
      <${Segments} label="Bot alerts" options=${alerts} value=${view.alerts} onChange=${(alerts) => act("chooseAlerts", { alerts })} />
    </${Section}>
    ${view.agents && html`
      <${Section} icon="monitor">
        <fieldset class="reach" role="presentation" disabled=${isAway}>
        ${otherHome(homes) && html`<p class="row about"><span>These are for <b>${otherHome(homes).name}</b>, the computer your bots live on.</span></p>`}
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
        </fieldset>
      </${Section}>`}
    ${homes && html`<${Section} icon="smartphone"><${DevicesEntry} homes=${homes} onOpen=${onDevices} /></${Section}>`}
    <${Section} icon="plug"><${PluginsEntry} ...${plugins} /></${Section}>
    <${AppPreferences} view=${view} version=${version} />
  </div>`;

/** ElevenLabs is a plugin, but this is where people look for a voice. */
function LifelikeVoice({ app, onOpen }) {
  const { is, what } = pluginStatus("elevenlabs", app);
  return html`<${Row} label="ElevenLabs voice" help=${is === "off" ? what ?? "A voice from your own account, for all bots." : is === "loading" ? null : what}>
    ${is === "connected" && html`<span class="connected"><${Icon} name="done" size=${13} />On</span>`}
    <button class="push" aria-label=${is === "off" && !what ? "Set up ElevenLabs" : "Manage ElevenLabs"} onClick=${() => onOpen("elevenlabs")}>${is === "off" && !what ? "Set up" : "Manage"}</button>
  </${Row}>`;
}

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
      ${!isHandheld && html`<${AppIcon} icon=${view.appIcon} bot=${view.bots.find(({ id }) => id === view.current) ?? view.bots[0]} onChange=${(icon) => act("chooseAppIcon", { icon })} />`}
      ${version && html`<${Row} label="GucciBot version"><span class="value selectable">${version}${isDevelopment && " (dev build)"}</span></${Row}>`}
      <${Row} label="Logs" title="What GucciBot wrote down about errors and why it closed. Your messages aren’t in it."><button class="push" onClick=${showLogs}>${isMac ? "Show in Finder" : "Open folder"}</button></${Row}>
      ${!isHandheld && !view.isPhone && html`<${Switch} label=${isMac ? "Show in menu bar" : "Show in system tray"} isOn=${view.showsInTray} onChange=${(on) => act("showInTray", { on })} />`}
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

/** How many replies a bot wrote, such as "12 to you, 5 to other bots". */
const written = ({ user, bots }) => [user && `${user} to you`, bots && `${bots} to other bots`].filter(Boolean).join(", ") || "None";

function Profile({ view, bot, plugins, onClose }) {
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
  const exportBundle = async () => {
    if (!await act("exportBundle", { id: bot.id })) return;
    setBundleCopied(true);
    clearTimeout(copiedTimer.current);
    copiedTimer.current = setTimeout(() => setBundleCopied(false), 2500);
  };
  const onEnter = (save) => (event) => {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    save();
  };
  const { speech } = plugins.app, voiceLabel = speech?.enabled ? "Local voice" : "Voice";
  const environments = view.environments ?? [];
  const homeEnv = bot.home ? environments.find((it) => it.id === bot.home) : null;
  const place = usePlace(), isElsewhere = place !== "this computer", ownHome = isElsewhere ? place : "This computer";
  const homeShown = !bot.home ? ownHome : (homeEnv?.name ?? bot.home);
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
          <option value="">${ownHome}</option>
          ${environments.map((env) => html`<option value=${env.id}>${env.name}${env.online ? "" : " (offline)"}</option>`)}
          ${bot.home && !homeEnv && html`<option value=${bot.home}>${bot.home}</option>`}
        </${Choice}>
        ${speech?.enabled && !speech.problem && html`<p class="row about">ElevenLabs is on for all bots. This voice is used as a fallback.</p>`}
      </${Section}>
      <${Replies} bot=${bot} />
      <${Section} icon="folder">
        <div class="row">
          <span>${isElsewhere ? `Attached folders on ${place}` : "Attached folders"}</span>
          ${!isElsewhere && html`<button class="push" disabled=${(bot.folders ?? []).length >= 32} onClick=${() => pickBotFolder(bot.id)}><${Icon} name="plus" size=${11} />Add folder…</button>`}
        </div>
        ${isElsewhere && html`<${FolderThere} bot=${bot} place=${place} />`}
        ${(bot.folders ?? []).length === 0
          ? html`<p class="row about">Attach repo or project folders so this bot can work in them under Workspace-only access.</p>`
          : bot.folders.map((folder) => html`<div class="row bot-folder" key=${folder}>
              <${Icon} name="folder" size=${12} />
              <span class="bot-folder-path" title=${folder}><${Middle} text=${folder} /></span>
              <button class="link" onClick=${() => act("removeBotFolder", { id: bot.id, folder })}>Remove</button>
            </div>`)}
      </${Section}>
      <${BotPlugins} ...${plugins} bot=${bot} />
    </div>
  </fieldset>`;
}

/** A folder on another computer can't be picked from here, so the user writes where it is. */
function FolderThere({ bot, place }) {
  const [folder, setFolder] = useState(""), send = useSend();
  const add = (event) => {
    event.preventDefault();
    send(() => act("addBotFolder", { id: bot.id, folder: folder.trim() }), () => setFolder(""));
  };
  return html`<form class="row env-connect" autocomplete="off" onSubmit=${add}>
    <label class="entry">Where it is on ${place}
      <input name="folder" value=${folder} autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="/home/you/projects/site" onInput=${(event) => setFolder(event.target.value)} />
    </label>
    <button class="push" disabled=${!folder.trim() || (bot.folders ?? []).length >= 32}>Add</button>
  </form>`;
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
      await tryAct("removeNote", { bot: bot.id, note: note.id });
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

const Replies = ({ bot }) => { const place = usePlace(); return html`
  <${Section} icon="chat">
    <${Row} label="Today"><span class="value">${written(bot.replies.today)}</span></${Row}>
    <${Row} label="Last 30 days"><span class="value">${written(bot.replies.month)}</span></${Row}>
    <p class="row about">Each reply counts toward the plan that runs this bot, also those to other bots. Only what GucciBot asked for on ${place} is counted.</p>
  </${Section}>`; };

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
