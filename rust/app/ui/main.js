// The main window: the bots in the sidebar, the conversation and the message being written.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, answerQuestion, checkUpdate, installUpdate, onMenu, pickImages, showSidebar, start, useElevenLabs, useUpdate } from "./app.js";
import { Alert, BotMenu, DeleteBot, NewBot, othersAlert, Sidebar } from "./bots.js";
import { Approvals, Composer } from "./composer.js";
import { Face, FaceLight, nextAppearance, Portrait } from "./face.js";
import { ChatHistory } from "./history.js";
import { Icon } from "./icons.js";
import { Images } from "./images.js";
import { MailCards } from "./mail.js";
import { Activity, tools, DictationControls, HangUpButton, HotkeyLabel, isDirect, isMac, Middle, MuteButton, Notice, Round, SoundLevel, WindowButtons } from "./parts.js";
import { Copy, hasMarkdown, Markdown } from "./markdown.js";
import { Proposal, Rules, RulesButton } from "./rules.js";
import { QuestionCard } from "./question.js";
import { Rounds } from "./rounds.js";
import { Settings } from "./settings.js";
import { Notion } from "./notion.js";
import { Tagged } from "./tags.js";
import { SecretCard } from "./vault.js";

const narrow = matchMedia("(max-width: 540.9px)");

/** The view of the chat the window shows. During a call that can be another one than the call is with, whose bot is
 * `caller` then. */
function looking(view) {
  const caller = view.glance && view.bots.find((it) => it.id === view.current);
  if (!caller) return { ...view, isOpening: view.phase.is === "opening" && !view.lines.length };
  const { bot, lines } = view.glance;
  return { ...view, caller, current: bot, lines: lines ?? [], isOpening: !lines, contact: null, phase: { is: "glancing" },
    mood: "awake", status: `On a call with ${caller.name}` };
}

function Main({ view: now, open }) {
  const view = looking(now), { caller } = view;
  const bot = view.bots.find((it) => it.id === view.current), isBroken = view.phase.is === "broken";
  const [sidebar, setSidebar] = useState(() => localStorage.getItem("showBotSidebar") !== "false");
  const speech = useElevenLabs(), [dismissed, dismiss] = useState(null);
  const [compact, setCompact] = useState(narrow.matches);
  const [appearance, setAppearance] = useState(() => open === "newBot" ? nextAppearance(view.bots) : null);
  const isMaking = appearance != null;
  const [leaving, setLeaving] = useState(null);
  const [panel, setPanel] = useState(["rounds", "roundAdd", "roundEdit"].includes(open) ? "rounds" : ["rules", "ruleCopy"].includes(open) ? "rules" : null);
  const [settingsPage, setSettings] = useState(["settings", "profile", "vault"].includes(open) ? open : null);
  const settings = settingsPage !== null;
  // Profile actions always address the bot on the call, even when browsing another chat.
  const shown = settings ? now : view;
  const showSettings = () => setSettings("settings");
  const active = settings ? "settings" : isMaking ? null : panel;
  const closePanel = () => {
    if (settings) {
      // Profile fields save on blur, including when Escape closes Settings.
      document.activeElement.blur();
      setSettings(null);
      return;
    }
    document.querySelector(".rules-button.open")?.focus();
    setPanel(null);
  };
  const make = () => {
    if (settings) closePanel();
    setAppearance((current) => current ?? nextAppearance(view.bots));
  };
  const cancel = () => {
    if (settings) closePanel();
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
  const canAttach = !caller && !isBroken && !view.draft.isImporting && !view.draft.isSending && view.draft.images.length < 8;

  useEffect(() => {
    const change = () => setCompact(narrow.matches);
    narrow.addEventListener("change", change);
    return () => narrow.removeEventListener("change", change);
  }, []);

  useEffect(() => void showSidebar(showsSidebar), [showsSidebar]);

  const fromMenu = useRef();
  fromMenu.current = (name) => {
    if (name === "settings") showSettings();
    if (name === "newBot" && view.isUsable) make();
    if (name === "chat" && settings) closePanel();
  };
  useEffect(() => {
    const stop = onMenu((name) => fromMenu.current(name));
    return () => stop?.then((it) => it());
  }, []);

  useLayoutEffect(() => {
    if (!active && !isMaking) document.querySelector(".writing textarea")?.focus({ preventScroll: true });
  }, [isMaking, settings]);

  useLayoutEffect(() => {
    const press = (event) => {
      if (document.querySelector("dialog") || event.isComposing) return;
      if (!settings && isMaking && event.key === "Escape") {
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
      if (key === "n" && event.shiftKey) view.isUsable && make();
      else if (settings) return;
      else if (!isMaking && key === "o") canAttach && pickImages();
      else if (key === ",") showSettings();
      else if (key === "s" && isMac && event.ctrlKey) toggleSidebar();
      else return;
      event.preventDefault();
    };
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  });

  return html`
    <div class=${`window ${showsSidebar ? "with-sidebar" : ""} ${compact ? "compact" : ""}`}>
      <${FaceLight} />
      ${showsSidebar && html`<${Sidebar} view=${shown} creating=${isMaking && !settings} settings=${settings} onSettings=${settings ? closePanel : showSettings} onMake=${make} onSwitch=${showChat} onDelete=${setLeaving}><${UpdateButton} sidebar /></${Sidebar}>`}
      <${Header} view=${shown} bot=${settings && caller ? caller : bot} caller=${settings ? null : caller} compact=${compact} open=${open} appearance=${settings ? null : appearance} alert=${showsSidebar ? null : othersAlert(shown)}
          onMake=${make} onCancel=${cancel} onSwitch=${showChat} onDelete=${setLeaving} onSidebar=${toggleSidebar} panel=${active} onPanel=${(name) => active === name ? closePanel() : name === "settings" ? showSettings() : setPanel(name)} />
      ${!showsSidebar && html`<${UpdateButton} />`}
      <main>
        <div class="conversation" inert=${isMaking || !!active}>
          <div class="chat"><${Messages} view=${view} /></div>
          ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
          ${speech?.enabled && speech.problem && speech !== dismissed && html`
            <${Notice} text="ElevenLabs paused. Using your local voice." dismiss=${() => dismiss(speech)}>
              <button class="link" onClick=${showSettings}>Settings</button>
            </${Notice}>`}
          ${view.agents?.approvals.length > 0 && html`<${Approvals} approvals=${view.agents.approvals} />`}
          ${view.mail && html`<${MailCards} key=${`mail ${bot.id}`} mail=${view.mail} bot=${bot} />`}
          ${view.notion?.bot === bot.id && html`<${Notion} key=${view.notion.id} request=${view.notion} />`}
          ${view.proposed?.bot === bot.id && html`<${Proposal} proposed=${view.proposed} bot=${bot} />`}
          ${view.secret?.bot === bot.id && html`<${SecretCard} key=${view.secret.name} asked=${view.secret} bot=${bot} />`}
          ${view.providerQuestion?.bot === bot.id && html`<${QuestionCard} key=${view.providerQuestion.request} heading=${`${bot.name} asks in T3 Code`}
              question=${view.providerQuestion} onAnswer=${(picked) => act("replyToProvider", { bot: bot.id, request: view.providerQuestion.request, picked })}
              onCancel=${() => act("replyToProvider", { bot: bot.id, request: view.providerQuestion.request, picked: null })} />`}
          ${view.question?.bot === bot.id && html`<${QuestionCard} key=${`question ${bot.id} ${view.question.text}`} heading=${`${bot.name} asks`}
              question=${view.question} onAnswer=${(picked) => answerQuestion(bot.id, picked)} onCancel=${() => answerQuestion(bot.id, null)} />`}
          ${isBroken && isDirect(view) ? html`<div class="try">
              <button class="push large" onClick=${() => act("runWith", { runner: "t3Code" })}>Use T3 Code</button>
              <button class="push large default" onClick=${() => act("tryAgain")}>Try Again</button>
            </div>`
            : isBroken ? html`<button class="push large default try" onClick=${() => act("tryAgain")}>Try Again</button>`
            : caller ? html`<div class="elsewhere"><span>You’re on a call with ${caller.name}.</span>
                <button class="push large default" aria-label=${`Switch the call to ${bot.name}`} disabled=${!view.isUsable} onClick=${() => act("putThrough", { id: bot.id })}><span>Switch to ${bot.name}</span></button>
                <span class="pair"><${MuteButton} view=${view} size=${34} /><${HangUpButton} size=${34} /></span></div>`
            : html`<${Composer} key=${`composer ${bot.id}`} view=${view} bot=${bot} canAttach=${canAttach} settings=${settings} onSettings=${showSettings} open=${open} />`}
        </div>
        <div hidden=${settings}>
          ${isMaking ? html`<${NewBot} view=${view} speech=${speech} appearance=${appearance} onChange=${setAppearance} onClose=${cancel} />`
            : panel === "rules" ? html`<${Rules} key=${bot.id} view=${view} bot=${bot} open=${open} suspended=${settings} onClose=${closePanel} />`
            : panel === "rounds" && html`<${Rounds} key=${`${bot.id}:${bot.away}`} view=${view} bot=${bot} open=${open}
                suspended=${settings} onSettings=${showSettings} onVault=${!caller && (() => setSettings("vault"))} onClose=${closePanel} />`}
        </div>
        ${settings && html`<${Settings} view=${now} open=${settingsPage} speech=${speech} onClose=${closePanel} />`}
      </main>
      ${leaving && html`<${DeleteBot} bot=${leaving} onClose=${() => setLeaving(null)} />`}
    </div>`;
}

function UpdateButton({ sidebar }) {
  const update = useUpdate();
  if (!update) return null;
  const { stage, version, percent, error } = update;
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
function Header({ view, bot, caller, compact, open, appearance, alert, onMake, onCancel, onSwitch, onDelete, onSidebar, panel, onPanel }) {
  const [menu, setMenu] = useState(null);
  const picker = useRef(), phase = view.phase.is;
  const isIdle = phase === "ready" || phase === "opening" && !view.isHandsFree;
  const showsLevel = view.isHandsFree || phase === "dictating" || phase === "listening", isUnderName = compact && showsLevel && !caller;
  useEffect(() => { if (open === "bots") setMenu(picker.current); }, []);
  const choose = (event) => setMenu(event.currentTarget);
  const label = (compact ? "Show bots" : "Toggle Sidebar") + (alert ? ", another bot has something for you" : "");

  return html`
    <header data-tauri-drag-region>
      <button class="tool toggle" aria-label=${label} title=${label} aria-haspopup=${compact ? "dialog" : null} onClick=${compact ? choose : onSidebar}>
        <${Icon} name="sidebar" size=${17} /><${Alert} kind=${alert} hidden />
      </button>
      ${appearance ? html`
        <div class="creation-title" data-tauri-drag-region><${Face} bot=${appearance} size=${24} still />New Bot</div>
      ` : html`
          <button class="picker" ref=${picker} data-activity=${view.mood === "awake" && bot.activity === "round" ? "round" : null}
            aria-label=${`Switch bots, ${bot.name}, ${view.status}`} aria-haspopup="dialog" title="Switch bots or create a bot" onClick=${choose}>
            <${Face} bot=${bot} mood=${view.mood} size=${28} live />
            <span class=${`who ${isUnderName ? "fixed" : ""}`}>
              <strong><${Middle} text=${bot.name} shrinks /></strong>
              ${isUnderName && !view.isMuted
                ? html`<${SoundLevel} bot=${bot} title=${view.status} />`
                : !isIdle && view.isUsable && !(compact && caller) && html`<small><${Middle} text=${view.isMuted && phase === "listening" ? "Muted" : view.status} shrinks /></small>`}
            </span>
            <${Icon} name="down" size=${10} />
          </button>`}
      <div class="call" data-tauri-drag-region>
        ${!compact && showsLevel && html`<${SoundLevel} bot=${caller ?? bot} title=${view.status} />`}
        ${!view.isHandsFree && phase === "listening" ? html`<${Round} size=${30} icon="up" kind="prominent" label="Send Recording" onClick=${() => act("sendRecording")} />`
            : view.isDictating && (appearance || panel === "settings") && html`<${DictationControls} view=${view} size=${30} />`}
      </div>
      ${panel === "settings" ? view.isHandsFree && html`<span class="pair"><${MuteButton} view=${view} size=${30} /><${HangUpButton} size=${30} /></span>`
        : appearance ? html`<button class="cancel" title="Cancel (Esc)" onClick=${onCancel}>Cancel</button>` : html`
        ${!caller && html`<${ChatHistory} key=${JSON.stringify([bot.id, bot.thread])} view=${view} bot=${bot} />`}
        <${RulesButton} bot=${bot} compact=${compact} isOpen=${panel === "rules"} onClick=${() => onPanel("rules")} />
        <${RulesButton} rounds bot=${bot} compact=${compact} isOpen=${panel === "rounds"} onClick=${() => onPanel("rounds")} />
        <button class="tool gear" aria-label="Settings" title="Settings" onClick=${() => onPanel("settings")}><${Icon} name="gear" size=${16.5} /></button>`}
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

function Messages({ view: latest }) {
  const view = useOpened(latest), bot = view.bots.find((it) => it.id === view.current);
  const working = view.phase.is === "thinking" && !view.draft.isSending && bot.activity !== "waiting";
  const rounds = (bot.rounds ?? []).filter((round) => view.runningRounds?.includes(round.id));
  if (view.lines.length || view.earlier || working || rounds.length) {
    return html`<${Transcript} key=${bot.id} view=${view} bot=${bot} working=${working} rounds=${rounds} />`;
  }
  if (view.isOpening) return html`<div class="opening" role="status">Opening chat…</div>`;
  return html`<${Welcome} view=${view} bot=${bot} isBroken=${view.phase.is === "broken"} />`;
}

/** Shows as much as there's room for. */
function Welcome({ view, bot, isBroken }) {
  const place = useRef(), [height, setHeight] = useState(Infinity);
  useLayoutEffect(() => {
    const measure = () => setHeight(place.current.clientHeight);
    measure();
    const watcher = new ResizeObserver(measure);
    watcher.observe(place.current);
    return () => watcher.disconnect();
  }, []);
  const ready = view.phase.is === "ready";
  return html`<div class="welcome" ref=${place}>
    ${height >= 230 ? html`
      <${Portrait} bot=${bot} mood=${view.mood} size=${96} live />
      ${ready ? html`<h1>How can I help?</h1>
          <p class="hint">${!view.hasMicrophone ? "Type a message or attach an image" : view.hasHotkey ? html`Hold <${HotkeyLabel} keys=${view.shortcut} /> to talk from anywhere` : "Pick a hotkey in settings to talk from anywhere"}</p>`
        : isBroken ? html`<h2>Couldn’t start ${bot.name}</h2><p class="selectable">${view.status}</p>`
        : html`<h3 role="status">${view.status}</h3>`}`
    : height >= 74 && html`<div class="short"><${Face} bot=${bot} mood=${view.mood} size=${50} live /><span class="selectable">${view.status}</span></div>`}
  </div>`;
}

function readingPosition(node) {
  const rows = node.firstElementChild.children, top = node.scrollTop;
  let first = 0, last = rows.length - 1;
  while (first < last) {
    const middle = Math.floor((first + last) / 2), row = rows[middle];
    if (row.offsetTop + row.offsetHeight <= top) first = middle + 1;
    else last = middle;
  }
  const line = rows[first]?.matches(".earlier") ? rows[first + 1] : rows[first];
  return line && { line, offset: line.offsetTop - top };
}

function Transcript({ view, bot, working, rounds }) {
  const place = useRef(), anchor = useRef(null), top = useRef(0);
  const [away, setAway] = useState(false);
  const scroll = () => {
    const node = place.current, at = anchor.current;
    const atEnd = node.scrollHeight - node.scrollTop - node.clientHeight < 12;
    if (atEnd && (!at || node.scrollHeight > node.clientHeight)) anchor.current = null;
    else if (!at?.line.isConnected || at.line.offsetTop - node.scrollTop !== at.offset) anchor.current = readingPosition(node);
    setAway(!atEnd);
    top.current = node.scrollTop;
  };
  // The event for what `follow` did comes late. If the chat or a card below it grew meanwhile, it would pass for the user leaving the end.
  const scrolled = () => place.current.scrollTop !== top.current && scroll();
  const follow = () => {
    const node = place.current, at = anchor.current;
    if (!at) node.scrollTop = node.scrollHeight;
    else if (at.line.isConnected) node.scrollTop = at.line.offsetTop - at.offset;
    scroll();
  };
  useLayoutEffect(follow, [view.lines]);
  // Pictures and the size of the window change the height too.
  useLayoutEffect(() => {
    const watcher = new ResizeObserver(follow);
    watcher.observe(place.current);
    watcher.observe(place.current.firstElementChild);
    return () => watcher.disconnect();
  }, []);
  const latest = () => {
    anchor.current = null;
    follow();
  };
  const pause = () => { anchor.current = readingPosition(place.current); };

  return html`<div class="timeline"><div class="transcript" ref=${place} onScroll=${scrolled} tabindex="-1">
    <div role="log">
      ${view.earlier && html`<button class="link earlier" disabled=${view.earlier === "loading"} onClick=${() => { pause(); act("loadEarlier", { id: bot.id }); }}>
        ${view.earlier === "loading" ? "Loading…" : view.earlier === "failed" ? "Retry loading earlier messages" : "Load earlier"}
      </button>`}
      ${view.lines.map((line, i) => html`<${Line} key=${line.id} line=${line} previous=${view.lines[i-1]?.kind.type} pause=${pause} bot=${bot} bots=${view.bots} />`)}
      ${working && html`<${Working} bot=${bot} label=${view.currentStep || "Working…"} />`}
      ${rounds.map((round) => {
        const steps = view.roundActivity?.[round.id] ?? [];
        const current = steps.findLast((step) => step.status === "running");
        const needsAttention = bot.activity === "waiting" || view.waiting?.includes(bot.id)
          || view.secret?.bot === bot.id
          || view.agents?.approvals?.some((approval) =>
            approval.title === bot.name || (round.thread && approval.thread === round.thread));
        const stepLabel = needsAttention ? "Waiting for your response"
          : current ? tools[current.tool] : "Running…";
        return html`<div class=${`round-run-card live ${needsAttention ? "needs-attention" : ""}`} key=${round.id} role="status">
          <div class="round-run-head">
            <${Icon} name=${round.source?.task ? "task" : "rounds"} size=${12} />
            <strong>${round.name}</strong>
            ${round.runIn === "thread" && html`<span class="round-run-meta">Background thread</span>`}
            <span class=${`round-pill ${needsAttention ? "attention" : "running"}`}>${needsAttention ? "Needs attention" : "Running"}</span>
          </div>
          <div class="round-run-step">${stepLabel}</div>
          ${steps.length > 0 && html`<${Activity} steps=${steps} pause=${pause} />`}
        </div>`;
      })}
    </div>
    </div>
    ${away && html`<button class="latest" onClick=${latest}><${Icon} name="down" size=${16} />Jump to latest</button>`}
  </div>`;
}

const Working = ({ bot, label }) => html`
  <div class="working" role="status"><${Face} bot=${bot} size=${29} still lit /><span>${label}</span></div>`;

function Fold({ children, pause }) {
  const body = useRef();
  const [tall, setTall] = useState(false), [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(() => setTall(body.current.offsetHeight > 180));
    observer.observe(body.current);
    return () => observer.disconnect();
  }, []);
  return html`<div class=${tall && !open ? "folded" : ""}><div ref=${body}>${children}</div></div>
    ${tall && html`<button class="more" aria-expanded=${open} onClick=${() => { pause(); setOpen(!open); }}>${open ? "Show less" : "Show more"}</button>`}`;
}

function parseRoundNotice(type, name) {
  if (type !== "news" || !name) return null;
  if (name.startsWith("Round failed · ")) {
    return { title: name.slice("Round failed · ".length), status: "failed", label: "Failed" };
  }
  if (name.startsWith("Round · ")) {
    return { title: name.slice("Round · ".length), status: "completed", label: "Completed" };
  }
  return null;
}

function Line({ line, previous, pause, bot, bots }) {
  const [open, setOpen] = useState(false);
  const { type, name } = line.kind;
  const mine = type === "user", note = type === "note" || type === "news", sent = type === "sent" || type === "sentThread";
  if (type === "activity") return html`<${Activity} steps=${name} pause=${pause} />`;
  if (type === "moved") return html`<div class="moved">Now on ${name}</div>`;
  const roundNotice = parseRoundNotice(type, name);
  const time = Date.parse(line.createdAt);
  if (roundNotice) {
    return html`<div class="line note round-notice" aria-label=${`Round ${roundNotice.title}, ${roundNotice.label}`}>
      <div class=${`round-run-card ${roundNotice.status}`}>
        <div class="round-run-head">
          <${Icon} name="rounds" size=${12} />
          <strong>${roundNotice.title}</strong>
          <span class=${`round-pill ${roundNotice.status}`}>${roundNotice.label}</span>
          ${Number.isFinite(time) && html`<time datetime=${line.createdAt}>${new Date(time).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</time>`}
        </div>
        ${line.text && html`<div class="round-run-body"><${Fold} pause=${pause}><${Markdown} text=${line.text} /><//></div>`}
        <div class="message-tools">
          ${line.text && html`<${Copy} text=${line.text} />`}
        </div>
      </div>
    </div>`;
  }
  const same = type === previous || (!mine && !note && ["reply", "found", "sent", "sentThread"].includes(previous));
  const images = line.images.length ? html`<${Images} images=${line.images} />`
    : line.imageCount > 0 && html`<div class="image-count"><${Icon} name="photo" size=${12} />${line.imageCount === 1 ? "1 image attached" : `${line.imageCount} images attached`}</div>`;
  const style = mine ? "mine" : note ? "note" : "theirs";
  return html`<div class=${"line " + style + (same ? " same" : "")} aria-label=${mine ? "You" : note ? "Note" : bot.name}>
    ${note ? html`<${Icon} name="note" size=${13} />` : !mine && !same && html`<${Face} bot=${bot} size=${29} still />`}
    <div class=${sent ? "message sent" : "message"}>
      ${note && name && html`<strong>${name}</strong>
        ${Number.isFinite(time) && html`<time datetime=${line.createdAt}>${new Date(time).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</time>`}`}
      ${images}
      ${sent && html`<button class="recipient" aria-expanded=${open} onClick=${() => { pause(); setOpen(!open); }}>
        <${Icon} name=${open ? "down" : "chevron"} size=${14} />Sent to ${name}
        ${!open && html`<span>${line.text}</span>`}
      </button>`}
      ${sent ? open && html`<${Markdown} text=${line.text} />` : line.text && html`<${Fold} pause=${pause}>
        ${mine ? (hasMarkdown(line.text) ? html`<${Markdown} text=${line.text} bots=${bots} />` : html`<p><${Tagged} text=${line.text} bots=${bots} /></p>`)
          : type === "found" ? html`<p class="selectable">${line.text}</p>` : html`<${Markdown} text=${line.text} />`}
      <//>`}
      <div class="message-tools">
        ${!(note && name) && Number.isFinite(time) && html`<time datetime=${line.createdAt}>${new Date(time).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</time>`}
        ${line.text && html`<${Copy} text=${line.text} />`}
      </div>
    </div>
  </div>`;
}

// Clicking a button leaves the cursor in the message, and closing a menu brings it back there.
addEventListener("mousedown", (event) => !document.querySelector(".settings") && event.target.closest("button") && event.preventDefault());

start(Main);
