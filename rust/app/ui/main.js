// The main window: the bots in the sidebar, the conversation and the message being written.
import { createStickToBottom } from "./vendor/ui-sdk.js";
import "./tooltips.js";
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, answerQuestion, attachDropped, checkUpdate, installUpdate, onDropped, onMenu, otherHome, pickImages, showSidebar, start, tryAct, useElevenLabs, useHomes, useUpdate } from "./app.js";
import { Alert, BotMenu, DeleteBot, doing, NewBot, othersAlert, Sidebar } from "./bots.js";
import { Approvals, Composer } from "./composer.js";
import { Face, nextAppearance, Portrait, useTint } from "./face.js";
import { FirstStart, isFirstStart, NoHome } from "./first-start.js";
import { ChatHistory } from "./history.js";
import { Asks } from "./account.js";
import { AwayLine, forDevice, HomeButton, useAway, useOffered } from "./homes.js";
import { MoveNote } from "./moving.js";
import { Icon } from "./icons.js";
import { Images } from "./images.js";
import { MailCards } from "./mail.js";
import { Palette, PaletteButton } from "./palette.js";
import { Activity, toolIcons, tools, Turning, DictationControls, Failed, HangUpButton, HotkeyLabel, isDirect, isMac, Middle, MuteButton, Notice, Round, Shown, SoundLevel, WindowButtons } from "./parts.js";
import { Copy, MessageBody } from "./markdown.js";
import { Proposal, RulesButton } from "./rules.js";
import { QuestionCard } from "./question.js";
import { useNotion } from "./plugin-notion.js";
import { PluginSetup } from "./plugins.js";
import { ChooseProvider, SignInButton, SignInHelp, signInOf } from "./providers.js";
import { Settings } from "./settings.js";
import { Notion } from "./notion.js";
import { SecretCard } from "./vault.js";

const narrow = matchMedia("(max-width: 581.9px)");

/** The view of the chat the window shows. During a call that can be another one than the call is with, whose bot is
 * `caller` then. */
function looking(view) {
  const caller = view.glance && view.bots.find((it) => it.id === view.current);
  if (!caller) return { ...view, isOpening: view.phase.is === "opening" && !view.lines.length };
  const { bot, lines } = view.glance;
  return { ...view, caller, current: bot, lines: lines ?? [], isOpening: !lines, contact: null, phase: { is: "glancing" },
    mood: "awake", status: `On a call with ${caller.name}` };
}

/** The view while its home can't be reached: what was there stays, but nothing can be asked of the bots. */
const asleep = (view) => ({ ...view, isUsable: false, canDictate: false, canSteer: false, mood: "asleep",
  phase: ["thinking", "speaking"].includes(view.phase.is) ? { is: "ready" } : view.phase });

function Main({ view: told, open }) {
  const known = useHomes();
  // It hears of another home a moment before it has the view of its bots.
  const homes = known && { ...known, current: told.at ?? known.current };
  const latest = forDevice(told, homes), home = otherHome(homes), away = useAway(homes), isAway = !!away?.isShown;
  const now = isAway ? asleep(latest) : latest, view = looking(now), { caller } = view;
  const bot = view.bots.find((it) => it.id === view.current), isBroken = view.phase.is === "broken";
  // Whose chat it is. The first bot has the same id on every computer.
  const chat = `${homes?.current ?? "this"} ${bot.id}`;
  // Joining another home from there is still a part of it, until that home is the one in use.
  const isFirst = useRef(false);
  if (isFirstStart(view, homes)) isFirst.current = true;
  const isChoosing = view.phase.is === "choosing", signIn = isBroken && signInOf(view);
  // An empty chat says it in place of the messages.
  const trouble = signIn?.problem ?? (view.lines.length > 0 && view.status);
  const [sidebar, setSidebar] = useState(() => localStorage.getItem("showBotSidebar") !== "false");
  const speech = useElevenLabs(), [dismissed, dismiss] = useState(null);
  const [compact, setCompact] = useState(narrow.matches);
  const [appearance, setAppearance] = useState(() => open === "newBot" ? nextAppearance(view.bots) : null);
  const isMaking = appearance != null;
  const [leaving, setLeaving] = useState(null);
  const [palette, setPalette] = useState(false);
  // Such as `profile`, or `plugins:gmail` for one of them.
  const [first, one = null] = typeof open === "string" ? open.split(":") : [];
  const [panel, setPanel] = useState(["rounds", "roundAdd", "roundEdit"].includes(open) ? "rounds"
    : ["rules", "ruleCopy"].includes(open) ? "rules" : ["settings", "devices", "profile", "vault", "plugins"].includes(first) ? first : null);
  const [plugin, setPlugin] = useState(first === "plugins" ? one : null), [setup, setSetup] = useState(null);

  const [temporaryPage, setTemporaryPage] = useState(null);
  const active = temporaryPage ?? (isMaking ? null : panel);
  const area = useRef(), [split, setSplit] = useState(false);
  useLayoutEffect(() => {
    const minimumChat = 380, minimumPanel = 410;
    const resize = new ResizeObserver(([entry]) => setSplit(entry.contentRect.width >= minimumChat + minimumPanel));
    resize.observe(area.current);
    return () => resize.disconnect();
  }, []);
  useTint(isMaking && !active ? appearance : bot);
  const appSettings = active === "settings", isPage = appSettings || ["plugins", "devices"].includes(active);
  const notion = useNotion(active === "plugins" || active === "profile", view.bots), app = { view: now, speech, notion, home: home?.name };
  const covered = isMaking || isPage || (!!active && !split);
  /** `which` is the plugin to manage, for `plugins`. */
  const show = (name, which = null) => {
    setPlugin(which);
    if (!document.activeElement.closest(".settings-tabs")) document.activeElement.blur();
    if (isMaking || (temporaryPage && name !== panel)) setTemporaryPage(name);
    else {
      setTemporaryPage(null);
      setPanel(name);
    }
  };
  const showSettings = () => show("settings");
  const showPlugins = (which = null) => show("plugins", which);
  const closePanel = () => {
    document.activeElement.blur();
    if (temporaryPage) setTemporaryPage(null);
    else setPanel(null);
  };
  const make = () => {
    if (active) closePanel();
    setAppearance((current) => current ?? nextAppearance(view.bots));
  };
  const cancel = () => {
    if (active) closePanel();
    setAppearance(null);
  };
  // Picking a bot shows its chat, whatever was open over the last one.
  const showChat = () => {
    cancel();
    setPanel(null);
  };
  const showsSidebar = !compact && sidebar;
  const toggleSidebar = () => {
    if (compact) return document.querySelector(".toggle").click();
    localStorage.setItem("showBotSidebar", !showsSidebar);
    setSidebar(!showsSidebar);
  };
  const showDevices = () => show("devices");
  // The first start takes it itself, unless something is open over it.
  useOffered(homes, () => {
    setPalette(false);
    showDevices();
  });
  const canAttach = !away && !caller && !isBroken && !isChoosing && !view.draft.isImporting && !view.draft.isSending && view.draft.images.length < 8;

  const commands = () => {
    const items = [
      { id: "settings", label: "Settings", icon: "gear", keywords: "preferences,general", hint: isMac ? "⌘," : "Ctrl+,", run: showSettings },
      { id: "plugins", label: "Plugins", icon: "plug", keywords: "connections,integrations,connect,t3 code,notion,gmail,outlook,calendar,elevenlabs", run: () => showPlugins() },
      homes && { id: "devices", label: "Devices", icon: "laptop", keywords: "homes,computer,server,join,add a device,code,link,connect,account,sign in,email", run: showDevices },
      { id: "profile", label: "Bot Profile", icon: "robot", keywords: "identity,voice,job,skills", hint: (caller || bot).name, run: () => show("profile") },
      { id: "vault", label: "Vault", icon: "lock", keywords: "secrets,credentials,keys", hint: (caller || bot).name, run: () => show("vault") },
    ].filter(Boolean);

    if (isChoosing) return items.slice(0, 1);
    if (isMaking || temporaryPage || document.querySelector(".add-rule input")?.value) return items;
    items.push(
      { id: "rules", label: "Rules", icon: "rules", keywords: "instructions,permissions", hint: bot.name, run: () => show("rules") },
      { id: "rounds", label: "Rounds", icon: "rounds", keywords: "schedule,tasks", hint: bot.name, run: () => show("rounds") },
    );
    if (view.isUsable) {
      items.unshift({ id: "newBot", label: "New Bot", icon: "plus", keywords: "create,add", hint: isMac ? "⇧⌘N" : "Ctrl+Shift+N", run: make });
      for (const other of view.bots) {
        items.push({ id: `bot-${other.id}`, label: other.name, bot: other, keywords: "switch bot,chat",
          hint: other.id === view.current ? "Current" : other.job, run: () => {
            showChat();
            act("switchTo", { id: other.id });
          } });
      }
    }
    return items;
  };

  useEffect(() => {
    const change = () => setCompact(narrow.matches);
    narrow.addEventListener("change", change);
    return () => narrow.removeEventListener("change", change);
  }, []);

  useEffect(() => void showSidebar(showsSidebar), [showsSidebar]);

  const fromMenu = useRef();
  fromMenu.current = (name) => {
    setPalette(false);
    if (name === "settings") {
      if (document.querySelector(".bot-panel :is(.rules, .rounds) dialog")) setTemporaryPage("settings");
      else showSettings();
    }
    if (name === "newBot" && view.isUsable) make();
    if (name === "chat" && active) closePanel();
  };
  useEffect(() => {
    const stop = onMenu((name) => fromMenu.current(name));
    return () => stop?.then((it) => it());
  }, []);

  // New Bot takes what's dropped while it's open.
  useEffect(() => {
    if (isMaking) return;
    const stop = onDropped(attachDropped);
    return () => stop?.then((it) => it());
  }, [isMaking]);

  useLayoutEffect(() => {
    if (!active && !isMaking) document.querySelector(".writing textarea")?.focus({ preventScroll: true });
  }, [isMaking, !!active]);

  useLayoutEffect(() => {
    const press = (event) => {
      if (document.querySelector("dialog") || event.isComposing || event.defaultPrevented) return;
      if (!active && isMaking && event.key === "Escape") {
        event.preventDefault();
        cancel();
        return;
      }
      if (active && event.key === "Escape") {
        event.preventDefault();
        closePanel();
        return;
      }
      if (!(isMac ? event.metaKey : event.ctrlKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key === "k" && !event.shiftKey) {
        if (active && [...document.querySelectorAll(".credentials input")].some((input) => input.value)) return;
        setPalette(true);
      }
      else if (key === "n" && event.shiftKey) view.isUsable && make();
      else if (key === ",") showSettings();
      else if (!covered && key === "o") canAttach && pickImages();
      else if (key === "s" && isMac && event.ctrlKey) toggleSidebar();
      else return;
      event.preventDefault();
    };
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  });

  return html`
    <div class=${`window ${showsSidebar ? "with-sidebar" : ""} ${compact ? "compact" : ""} ${split ? "split" : ""}`}>
      ${showsSidebar && html`<${Sidebar} view=${view} creating=${isMaking && !active} settings=${appSettings} onSettings=${appSettings ? closePanel : showSettings}
        plugins=${active === "plugins"} onPlugins=${active === "plugins" ? closePanel : () => showPlugins()} onMake=${make} onPalette=${() => setPalette(true)}
        onSwitch=${showChat} onDelete=${setLeaving}><${UpdateButton} sidebar /><${HomeButton} home=${home} isAway=${isAway} onClick=${showDevices} /></${Sidebar}>`}
      <${Header} view=${view} bot=${bot} caller=${caller} compact=${compact} open=${open} appearance=${active ? null : appearance} alert=${showsSidebar ? null : othersAlert(view)}
          onMake=${make} onCancel=${cancel} onSwitch=${showChat} onDelete=${setLeaving} onSidebar=${toggleSidebar} onPalette=${showsSidebar ? null : () => setPalette(true)}
          panel=${active} covered=${covered} onPanel=${(name) => active === name ? closePanel() : show(name)} />
      ${!showsSidebar && html`<${UpdateButton} />`}
      <main ref=${area}>
        <div class="conversation" inert=${covered}>
          <${AwayLine} away=${away} onDevices=${showDevices} />
          ${homes && html`<${MoveNote} homes=${homes} /><${Asks} homes=${homes} />`}
          ${bot.livesOn && html`<${CopyNote} bot=${bot} onDevices=${homes && showDevices} />`}
          ${isChoosing ? isFirst.current && homes.current === "this" ? html`<${FirstStart} view=${view} homes=${homes} isCovered=${covered} />` : html`<${ChooseProvider} providers=${view.agents.providers} />`
            : html`<div class="chat"><${Messages} view=${view} show=${show} /></div>`}
          <${Failed} isLast />
          ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
          ${speech?.enabled && speech.problem && speech !== dismissed && html`
            <${Notice} text="ElevenLabs paused. Using your local voice." dismiss=${() => dismiss(speech)}>
              <button class="link" onClick=${() => showPlugins("elevenlabs")}>Manage</button>
            </${Notice}>`}
          <fieldset class="reach" role="presentation" disabled=${isAway}>
          ${view.agents?.approvals.length > 0 && html`<${Approvals} approvals=${view.agents.approvals} />`}
          ${view.mail && html`<${MailCards} key=${`mail ${chat}`} mail=${view.mail} bot=${bot} />`}
          ${view.notion?.bot === bot.id && html`<${Notion} key=${view.notion.id} request=${view.notion} />`}
          ${view.proposed?.bot === bot.id && html`<${Proposal} key=${`${chat} ${view.proposed.id}`} proposed=${view.proposed} bot=${bot} />`}
          ${view.secret?.bot === bot.id && html`<${SecretCard} key=${`${chat} ${view.secret.id}`} asked=${view.secret} bot=${bot} />`}
          ${view.providerQuestion?.bot === bot.id && html`<${QuestionCard} key=${view.providerQuestion.request} heading=${`${bot.name} asks in T3 Code`}
              question=${view.providerQuestion} onAnswer=${(picked) => tryAct("replyToProvider", { bot: bot.id, request: view.providerQuestion.request, picked })}
              onCancel=${() => tryAct("replyToProvider", { bot: bot.id, request: view.providerQuestion.request, picked: null })} />`}
          ${view.question?.bot === bot.id && html`<${QuestionCard} key=${`${chat} ${view.question.id}`} heading=${`${bot.name} asks`}
              question=${view.question} onAnswer=${(picked) => answerQuestion(view.question.id, picked)} onCancel=${() => answerQuestion(view.question.id, null)} />`}
          </fieldset>
          ${isChoosing ? null
            : signIn?.is === "signingIn" ? html`<div class="signing-in">
              <span role="status"><${Turning} />Continue in your browser.</span>
              <${SignInButton} provider=${signIn} kind="large" /><${SignInHelp} provider=${signIn} /></div>`
            : isBroken ? html`${trouble && html`<p class="signing-in" role="alert">${trouble}</p>`}<div class="try">
              ${isDirect(view) && view.agents.hasT3Code && html`<button class="push large" onClick=${() => act("runWith", { runner: "t3Code" })}>Use T3 Code</button>`}
              <button class=${`push large ${signIn ? "" : "default"}`} onClick=${() => act("tryAgain")}>Try Again</button>
              ${signIn && html`<${SignInButton} provider=${signIn} kind="large default" />`}
            </div>`
            : caller ? html`<div class="elsewhere"><span>You’re on a call with ${caller.name}.</span>
                <button class="push large default" aria-label=${`Switch the call to ${bot.name}`} disabled=${!view.isUsable} onClick=${() => act("putThrough", { id: bot.id })}><span>Switch to ${bot.name}</span></button>
                <span class="pair"><${MuteButton} view=${view} size=${34} /><${HangUpButton} size=${34} /></span></div>`
            : html`<${Composer} key=${`composer ${chat}`} whose=${chat} view=${view} bot=${bot} away=${away} canAttach=${canAttach} settings=${covered} onConnect=${() => showPlugins("t3code")} open=${open} />`}
        </div>
        ${isMaking && html`<div hidden=${!!active}><${NewBot} view=${view} speech=${speech} appearance=${appearance} onChange=${setAppearance} onClose=${cancel} /></div>`}
        ${active && !isPage && covered && !isMaking && html`<div class="panel-backdrop" onClick=${closePanel}></div>`}
        ${active && html`<${Settings} key=${bot.id} view=${now} chat=${view} bot=${bot} page=${active} setPage=${show}
          homes=${homes} away=${away} suspended=${temporaryPage && panel} plugins=${{ app, open: plugin, onOpen: showPlugins, onSetup: setSetup }} open=${open} onClose=${closePanel} />`}
      </main>
      ${setup && html`<${PluginSetup} key=${setup.id} app=${app} setup=${setup} onClose=${() => setSetup(null)} onManage=${showPlugins} />`}
      ${leaving && html`<${DeleteBot} bot=${leaving} onClose=${() => setLeaving(null)} />`}
      ${palette && html`<${Palette} commands=${commands()} onClose=${() => setPalette(false)} />`}
    </div>`;
}

/** For a bot that an older GucciBot copied here from the computer it lives on. */
const CopyNote = ({ bot: { name, livesOn }, onDevices }) => html`<div class="away" role="note"><div>
  <${Icon} name="monitor" size=${14} />
  <span><strong>This is a copy of <${Shown} text=${name} /></strong><small>${name}’s own chat and rounds are on ${livesOn}. To use them here, join that computer under Settings → Devices.</small></span>
  ${onDevices && html`<button class="push" onClick=${onDevices}>Devices</button>`}
</div></div>`;

function UpdateButton({ sidebar }) {
  const update = useUpdate();
  if (!update) return null;
  const { stage, version, percent, error } = update;
  if (stage === "development") return sidebar && html`<div class="update"><span class="dev-build" title="This is a development build. It doesn’t get updates.">Dev build</span></div>`;
  const ready = stage === "ready";
  const quiet = stage === "idle" || stage === "current";
  if (!sidebar && quiet) return null;
  const busy = ["checking", "downloading", "installing"].includes(stage);
  const label = {
    idle: "Check for updates",
    current: "Up to date",
    checking: "Checking…",
    downloading: percent == null ? "Downloading…" : `Downloading ${percent}%`,
    ready: error ? "Retry install" : "Update & restart",
    installing: "Installing…",
    failed: "Retry update",
  }[stage];
  const problem = ready ? "Install failed" : update.download ? "Download failed" : "Update check failed";
  const title = error || (quiet ? "Check for updates" : version ? `${label} · ${version}` : label);
  return html`<div class="update" role="status">
    ${error && html`<span title=${error}>${problem}</span>`}
    <button class=${quiet ? "link" : "start"} title=${title} disabled=${busy} onClick=${ready ? installUpdate : checkUpdate}>
      ${label}
    </button>
  </div>`;
}

/** `alert` is what the hidden bots have for the user, shown on the button that brings them back. `caller` is the bot on
 * the line while the window shows another one. */
function Header({ view, bot, caller, compact, open, appearance, alert, onMake, onCancel, onSwitch, onDelete, onSidebar, onPalette, panel, covered, onPanel }) {
  const [menu, setMenu] = useState(null);
  const picker = useRef(), phase = view.phase.is;
  const isIdle = (phase === "ready" || phase === "opening" && !view.isHandsFree) && view.mood !== "thinking";
  const showsLevel = view.isHandsFree || phase === "dictating" || phase === "listening", isUnderName = compact && showsLevel && !caller;
  useEffect(() => { if (open === "bots") setMenu(picker.current); }, []);
  const choose = (event) => setMenu(event.currentTarget);
  const label = (compact ? "Show bots" : "Toggle Sidebar") + (alert ? ", another bot has something for you" : "");

  return html`
    <header data-tauri-drag-region>
      <button class="tool toggle" aria-label=${label} title=${label} aria-haspopup=${compact ? "dialog" : null} onClick=${compact ? choose : onSidebar}>
        <${Icon} name="sidebar" size=${14} /><${Alert} kind=${alert} hidden />
      </button>
      ${phase === "choosing" ? html`<div class="creation-title" data-tauri-drag-region>GucciBot</div>`
      : appearance ? html`
        <div class="creation-title" data-tauri-drag-region><${Face} bot=${appearance} size=${24} still />New Bot</div>
      ` : html`
          <button class="picker" ref=${picker} data-activity=${view.mood === "awake" && bot.activity === "round" ? "round" : null}
            aria-label=${["Switch bots", bot.name, !(view.onlyShows && isIdle) && view.status].filter(Boolean).join(", ")} aria-haspopup="dialog" title="Switch bots or create a bot" onClick=${choose}>
            <${Face} bot=${bot} mood=${view.mood} size=${28} live />
            <span class=${`who ${isUnderName ? "fixed" : ""}`}>
              <strong><${Middle} text=${bot.name} shrinks /></strong>
              ${isUnderName && !view.isMuted
                ? html`<${SoundLevel} bot=${bot} title=${view.status} />`
                : !isIdle && view.isUsable && !(compact && caller) && html`<small><${Middle} text=${view.isMuted && phase === "listening" ? "Muted" : view.status} shrinks /></small>`}
            </span>
            <${Icon} name="down" size=${11} />
          </button>`}
      <div class="call" data-tauri-drag-region>
        ${!compact && showsLevel && html`<${SoundLevel} bot=${caller ?? bot} title=${view.status} />`}
        ${!view.isHandsFree && phase === "listening" ? html`<${Round} size=${30} icon="up" kind="prominent" label="Send Recording" onClick=${() => act("sendRecording")} />`
            : view.isDictating && covered && html`<${DictationControls} view=${view} size=${30} />`}
      </div>
      ${panel && covered ? view.isHandsFree && html`<span class="pair"><${MuteButton} view=${view} size=${30} /><${HangUpButton} size=${30} /></span>`
        : appearance ? html`<button class="cancel" title="Cancel (Esc)" onClick=${onCancel}>Cancel</button>`
        : phase === "choosing" ? html`<button class="tool gear" aria-label="Settings" title="Settings" onClick=${() => onPanel("settings")}><${Icon} name="gear" size=${14} /></button>` : html`
        ${onPalette && html`<${PaletteButton} onClick=${onPalette} />`}
        ${!caller && html`<${ChatHistory} key=${JSON.stringify([bot.id, bot.thread])} view=${view} bot=${bot} />`}
        <${RulesButton} bot=${bot} compact=${compact} isOpen=${panel === "rules"} onClick=${() => onPanel("rules")} />
        <${RulesButton} rounds bot=${bot} compact=${compact} isOpen=${panel === "rounds"} onClick=${() => onPanel("rounds")} />
        <button class="tool bot-settings" aria-label="Bot settings" title="Bot settings" aria-expanded=${!!panel} aria-controls="bot-panel"
          onClick=${() => onPanel(panel || "profile")}><${Icon} name="sliders" size=${14} /></button>
        <button class="tool gear" aria-label="Settings" title="Settings" onClick=${() => onPanel("settings")}><${Icon} name="gear" size=${14} /></button>`}
      <${WindowButtons} />
      ${menu && html`<${BotMenu} by=${menu} onSwitch=${onSwitch} view=${view} onMake=${onMake} onDelete=${onDelete} onClose=${() => setMenu(null)} />`}
    </header>`;
}

/** The view to show messages from: the last chat's, for the moment the next one takes to open. Then they change places
 * at once, with no empty one in between. */
function useOpened(view) {
  const last = useRef(view), [late, setLate] = useState(false), waits = view.isOpening && !late;
  useLayoutEffect(() => {
    if (!view.isOpening) return;
    const timer = setTimeout(() => setLate(true), 400);
    return () => (clearTimeout(timer), setLate(false));
  }, [view.isOpening, view.current]);
  useLayoutEffect(() => { if (!waits) last.current = view; });
  return waits ? last.current : view;
}

function Messages({ view: latest, show }) {
  const view = useOpened(latest), bot = view.bots.find((it) => it.id === view.current);
  // A bot also works when its chat didn't start the turn, such as for another bot. Cards say what it waits for.
  const working = view.isUsable && !view.draft.isSending && ["working", "typing", "speaking"].includes(bot.turn);
  const rounds = (bot.rounds ?? []).filter((round) => view.runningRounds?.includes(round.id));
  // The bot whose empty chat was here last, so its first message can move in like the ones after it.
  const welcomed = useRef();
  if (view.lines.length || view.earlier || working && view.phase.is === "thinking" || rounds.length) {
    return html`<${Transcript} key=${bot.id} view=${view} bot=${bot} working=${working} rounds=${rounds}
      isFirst=${welcomed.current === bot.id && view.lines.length === 1} />`;
  }
  if (view.isOpening) return html`<div class="opening"><span class="unseen" role="status">Opening chat…</span><i /><i /><i /><i /></div>`;
  welcomed.current = bot.id;
  return html`<${Welcome} key=${bot.id} view=${view} bot=${bot} isBroken=${view.phase.is === "broken"} working=${working} show=${show} />`;
}

/** What a new bot can be set up to do, each a shortcut to what's in the header or the message box. */
const starters = [
  { icon: "rules", title: "Give it a rule", about: "What it should always or never do", page: "rules" },
  { icon: "rounds", title: "Schedule a round", about: "Work it does by itself, on time", page: "rounds" },
  { icon: "skills", title: "Connect skills", about: "Workflows it can follow for you", page: "profile" },
];
const talking = { icon: "voice", title: "Talk hands-free", about: "Speak, and it answers out loud" };
const keeping = { icon: "lock", title: "Save a secret", about: "Keys for its tools, in the Vault", page: "vault" };

/** Shows as much as there's room for. */
function Welcome({ view, bot, isBroken, working, show }) {
  const place = useRef(), [height, setHeight] = useState(Infinity);
  const measure = () => {
    const room = place.current.clientHeight, cards = place.current.querySelector(".starters");
    if (cards) {
      cards.hidden = false;
      cards.hidden = cards.parentElement.offsetHeight > room - 24;
    }
    setHeight(room);
  };
  useLayoutEffect(measure);
  useLayoutEffect(() => {
    const watcher = new ResizeObserver(measure);
    watcher.observe(place.current);
    return () => watcher.disconnect();
  }, []);
  // The first message is on its way for a moment, which the message box says already.
  const ready = view.phase.is === "ready" || view.draft.isSending;
  const percent = /(\d+)%/.exec(view.status)?.[1];
  return html`<div class="welcome" ref=${place}>
    ${height >= 250 ? html`<div class=${isBroken ? "greeting broken" : "greeting"}>
      <${Portrait} bot=${bot} mood=${view.mood} size=${96} live />
      ${ready ? html`<h1>Hi, I’m ${bot.name}</h1>
          <p class="lead" title=${bot.job || null}>${bot.job || "How can I help?"}</p>
          <p class="hint" role=${working ? "status" : null}>${working ? progress(bot) : !view.hasMicrophone ? "Type a message or attach an image" : view.hasHotkey ? html`Hold <${HotkeyLabel} keys=${view.shortcut} /> to talk from anywhere` : "Pick a hotkey in settings to talk from anywhere"}</p>
          <div class="starters">${[...starters, view.hasMicrophone ? talking : keeping].map(({ icon, title, about, page }) => html`
            <button key=${title} disabled=${!page && !view.isUsable} onClick=${() => page ? show(page) : act("startCall")}>
              <i><${Icon} name=${icon} size=${14} /></i><span><strong>${title}</strong><small>${about}</small></span>
            </button>`)}
          </div>`
        : isBroken ? html`<h2>Couldn’t start ${bot.name}</h2><p class="lead selectable">${view.status}</p>`
        : html`<h3 role="status">${view.status}</h3>
          ${percent && html`<div class="progress" aria-hidden="true"><i style=${{ scale: `${percent / 100} 1` }} /></div>`}`}
      </div>`
    : height >= 74 && html`<div class="short"><${Face} bot=${bot} mood=${view.mood} size=${50} live /><span class="selectable">${view.status}</span></div>`}
  </div>`;
}

/** Tells the lines that came while the chat was open, which move in one by one, from those that were there when it
 * opened. `turn` goes up when another chat of the same bot takes its place, which enters as a whole again. */
function useArrivals(lines, isOpening, isFirst) {
  const chat = useRef();
  chat.current ??= { turn: 0, opened: !isFirst, known: new Set(isFirst ? [] : lines.map(({ id }) => id)), arrived: new Set() };
  const { known, arrived } = chat.current;
  const last = lines.findLastIndex(({ id }) => known.has(id));
  if (last < 0 && known.size && lines.length) {
    chat.current.turn++;
    chat.current.opened = true;
    arrived.clear();
  } else if (!isOpening) {
    for (const { id } of lines.slice(last + 1)) arrived.add(id);
  }
  chat.current.known = new Set(lines.map(({ id }) => id));
  return chat.current;
}

function Transcript({ view, bot, working, rounds, isFirst }) {
  const place = useRef();
  const [stick] = useState(() => createStickToBottom({ threshold: 12 }));
  const [position, setPosition] = useState(stick.get());
  const { turn, opened, arrived } = useArrivals(view.lines, view.phase.is === "opening", isFirst);
  // Expanding Markdown or resizing a window can grow the log without a new message.
  const lastId = view.lines.at(-1)?.id;
  const seen = useRef(lastId);
  useLayoutEffect(() => {
    if (position.atBottom) seen.current = lastId;
  }, [position.atBottom, lastId]);
  useLayoutEffect(() => {
    const unsubscribe = stick.subscribe(() => setPosition(stick.get()));
    const disconnect = stick.connect(place.current);
    return () => { unsubscribe(); disconnect(); };
  }, [stick]);
  useLayoutEffect(() => { if (turn) stick.scrollToBottom(); }, [turn]);
  const latest = () => stick.scrollToBottom({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  const pause = () => stick.release();
  // It keeps what it said while it leaves.
  const jump = useRef("Jump to latest");
  if (!position.atBottom) jump.current = position.unseen && seen.current !== lastId ? "New messages" : "Jump to latest";

  return html`<div class="timeline"><div class="transcript" ref=${place} tabindex="0" aria-label="Conversation">
    <div role="log" key=${turn} class=${opened ? "opened" : null}>
      ${view.earlier && html`<button class="push earlier" disabled=${view.earlier === "loading"} onClick=${() => { pause(); act("loadEarlier", { id: bot.id }); }}>
        ${view.earlier === "loading" ? html`<${Turning} />Loading…` : view.earlier === "failed" ? "Retry loading earlier messages" : "Load earlier"}
      </button>`}
      ${view.lines.map((line, i) => html`<${Line} key=${line.id} line=${line} previous=${view.lines[i-1]} arrives=${arrived.has(line.id)} pause=${pause} bot=${bot} bots=${view.bots} />`)}
      ${working && html`<${Working} bot=${bot} />`}
      ${rounds.map((round) => {
        const steps = view.roundActivity?.[round.id] ?? [];
        const current = steps.findLast((step) => step.status === "running");
        const needsAttention = bot.activity === "waiting" || view.waiting?.includes(bot.id)
          || view.secret?.bot === bot.id
          || view.agents?.approvals?.some((approval) =>
            approval.title === bot.name || (round.thread && approval.thread === round.thread));
        return html`<div key=${round.id} class=${needsAttention ? "round-run needs-attention" : "round-run"}>
          <div class="working" role="status">
            <${Face} bot=${bot} size=${28} still lit />
            <div>
              <div class="run-owner"><b>${bot.name}</b> <span class="outcome"><${Icon} name=${needsAttention ? "warning" : "rounds"} size=${10} />${needsAttention ? "Needs attention" : "Running round"}</span></div>
              <strong>${round.name}</strong>
              ${round.runIn === "thread" && html`<span class="current-tool"><${Icon} name="threads" size=${10} />Background thread</span>`}
              ${needsAttention ? html`<span class="current-tool">Waiting for your response</span>`
                : current && html`<span class="current-tool"><${Icon} name=${toolIcons[current.tool] ?? toolIcons.tool} size=${10} />${tools[current.tool] ?? tools.tool}</span>`}
            </div>
          </div>
          ${steps.length > 0 && html`<${Activity} steps=${steps} pause=${pause} />`}
        </div>`;
      })}
    </div>
    </div>
    <button class="latest" data-shown=${position.atBottom ? null : ""} data-new=${jump.current === "New messages" ? "" : null} onClick=${latest}><${Icon} name="down" size=${12} />${jump.current}</button>
  </div>`;
}

function progress(bot) {
  const label = doing(bot, bot.turn);
  return label === bot.step ? label : `${label}…`;
}

/** The face moves as in the sidebar, apart from the chat's own way to show work. */
const Working = ({ bot }) => html`
  <div class="working" role="status" data-activity=${bot.turn === "working" ? null : bot.turn}>
    <${Face} bot=${bot} mood=${bot.turn === "speaking" ? "speaking" : "awake"} size=${28} still lit /><span>${progress(bot)}</span>
  </div>`;

function Line({ line, previous, arrives, pause, bot, bots }) {
  const [open, setOpen] = useState(false);
  const { type, name } = line.kind;
  const mine = type === "user", note = type === "note" || type === "news", sent = type === "sent" || type === "sentThread";
  const entrance = arrives ? " arrives" : "";
  if (type === "activity") return html`<${Activity} steps=${name} pause=${pause} arrives=${arrives} />`;
  if (type === "moved") return html`<div class=${"moved" + entrance}>Now on ${name}</div>`;
  const report = type === "news" && /^Round( failed)? · (.+)$/s.exec(name);
  // Saved conversations encode incoming handoffs as quoted notes and round reports as named news.
  const received = type === "note" && /^(.+?) sent: “([\s\S]*)”$/.exec(line.text);
  const peer = (type === "sent" || received) && bots.find((item) => item.name === (received ? received[1] : name) && item.id !== bot.id);
  const text = received ? received[2] : line.text;
  const sender = received ? received[1] : mine ? "You" : type === "note" ? "Note" : type === "found" ? "App result" : type === "news" && !report ? name : bot.name;
  const time = Date.parse(line.createdAt);
  const same = (mine || type === "reply") && previous?.kind.type === type &&
    (!line.createdAt || !previous.createdAt || Math.abs(time - Date.parse(previous.createdAt)) < 5 * 60 * 1000);
  const images = line.images.length ? html`<${Images} images=${line.images} />`
    : line.imageCount > 0 && html`<div class="image-count"><${Icon} name="photo" size=${12} />${line.imageCount === 1 ? "1 image attached" : `${line.imageCount} images attached`}</div>`;
  const style = mine ? "mine" : report ? "report" : received || type === "news" ? "incoming" : note || type === "found" ? "note" : "theirs";
  const stamp = Number.isFinite(time) && html`<time datetime=${line.createdAt} title=${new Date(time).toLocaleString()}>
    ${new Date(time).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</time>`;
  const toggle = () => { pause(); setOpen(!open); };
  const events = { report: "rounds", incoming: type === "news" ? "threads" : "chat", note: type === "found" ? "cube" : "info" };
  return html`<div class=${"line " + style + (same ? " same" : "") + entrance} data-failed=${report?.[1] ? "true" : null}
      aria-label=${sent ? `${sender} sent to ${name}` : sender}>
    ${!mine && !same && (events[style] && !peer
      ? html`<span class="event-icon"><${Icon} name=${events[style]} size=${12} /></span>`
      : html`<${Face} bot=${received ? peer : bot} size=${28} still />`)}
    <div class=${sent ? "message sent" : "message"}>
      ${!same && (mine ? html`<span class="unseen">You</span>` : html`<div class="byline">
        <strong>${sender}</strong>
        ${report ? html`<span class="outcome"><${Icon} name=${report[1] ? "cross" : "check"} size=${10} line=${2.5} />${report[1] ? "Round failed" : "Round complete"}</span>`
          : type === "news" ? html`<span class="route">Thread update</span>` : (sent || received) && html`<span class="route">sent to</span>
            ${peer && html`<${Face} bot=${sent ? peer : bot} size=${18} still />`}
            <strong>${sent ? name : bot.name}</strong>${type === "sentThread" && html`<span class="route">Thread</span>`}`}
        ${stamp}
      </div>`)}
      ${report && html`<strong class="report-name">${report[2]}</strong>`}
      ${images}
      ${sent && html`<button class="recipient" aria-expanded=${open} aria-label=${`Sent to ${name}`} onClick=${toggle}>
        <span>${open ? "Hide message" : line.text}</span><${Icon} name="chevron" size=${11} />
      </button>`}
      ${text && (!sent || open) && html`<${MessageBody} text=${text} bots=${mine ? bots : null}
        plain=${type === "found" || !!received} sent=${sent} pause=${pause} />`}
      <div class="message-tools">
        ${(same || mine) && stamp}
        ${text && html`<${Copy} text=${text} bare />`}
      </div>
    </div>
  </div>`;
}

// Clicking a button leaves the cursor in the message, and closing a menu brings it back there.
addEventListener("mousedown", (event) => !document.querySelector(".bot-panel") && event.target.closest("button") && event.preventDefault());

start(Main, NoHome);
