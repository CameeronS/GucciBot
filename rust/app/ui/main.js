// The main window: the bots in the sidebar, the conversation and the message being written.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, installUpdate, onNewBot, openWindow, pickImages, showSidebar, start, useUpdate } from "./app.js";
import { BotMenu, DeleteBot, NewBot, Sidebar } from "./bots.js";
import { Composer } from "./composer.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { Images } from "./images.js";
import { HangUpButton, HotkeyLabel, isMac, MicrophoneButton, Middle, MuteButton, Notice, Round, SoundLevel, WindowButtons } from "./parts.js";

const narrow = matchMedia("(max-width: 539.9px)");

function Main({ view, open }) {
  const bot = view.bots.find((it) => it.id === view.current), isBroken = view.phase.is === "broken";
  const [sidebar, setSidebar] = useState(localStorage.getItem("showBotSidebar"));
  const [compact, setCompact] = useState(narrow.matches);
  const [isMaking, setMaking] = useState(open === "newBot");
  const [leaving, setLeaving] = useState(null);
  const update = useUpdate();
  const showsSidebar = sidebar === null ? view.bots.length > 1 : sidebar === "true";
  const toggleSidebar = () => {
    localStorage.setItem("showBotSidebar", !showsSidebar);
    setSidebar(String(!showsSidebar));
  };
  const canAttach = !isBroken && !view.draft.isImporting && !view.draft.isSending && view.draft.images.length < 8;

  useEffect(() => {
    const change = () => setCompact(narrow.matches);
    narrow.addEventListener("change", change);
    return () => narrow.removeEventListener("change", change);
  }, []);

  useEffect(() => void showSidebar(showsSidebar), [showsSidebar]);

  useEffect(() => {
    const stop = onNewBot(() => setMaking(true));
    return () => stop?.then((it) => it());
  }, []);

  useEffect(() => {
    const press = (event) => {
      if (document.querySelector("dialog") || !(isMac ? event.metaKey : event.ctrlKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key === "n" && event.shiftKey) view.isUsable && setMaking(true);
      else if (key === "n") view.isUsable && act("newConversation");
      else if (key === "o") canAttach && pickImages();
      else if (key === ",") openWindow("settings");
      else if (key === "s" && isMac && event.ctrlKey) toggleSidebar();
      else return;
      event.preventDefault();
    };
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  });

  const updateLabel = update && `Restart to update to ${update.version}`;
  const updateButton = update && html`<button class="start update" aria-label=${updateLabel} title=${updateLabel} disabled=${update.isInstalling} onClick=${installUpdate}>
    ${update.isInstalling ? "Updating…" : "Update"}
  </button>`;
  return html`
    <div class=${`window ${showsSidebar ? "with-sidebar" : ""} ${compact ? "compact" : ""}`}>
      ${showsSidebar && html`<${Sidebar} view=${view} onMake=${() => setMaking(true)} onDelete=${setLeaving}>${updateButton}</${Sidebar}>`}
      <${Header} view=${view} bot=${bot} compact=${compact} open=${open} onMake=${() => setMaking(true)} onDelete=${setLeaving} onSidebar=${toggleSidebar}>
        ${!showsSidebar && updateButton}
      </${Header}>
      <main>
        ${view.lines.length ? html`<${Transcript} key=${bot.id} view=${view} bot=${bot} />` : html`<${Welcome} view=${view} bot=${bot} isBroken=${isBroken} />`}
        ${view.problem && html`<${Notice} text=${view.problem} dismiss=${() => act("dismissProblem")} />`}
        ${isBroken
          ? html`<button class="push large default try" onClick=${() => act("tryAgain")}>Try Again</button>`
          : html`<${Composer} key=${`composer ${bot.id}`} view=${view} bot=${bot} canAttach=${canAttach} />`}
      </main>
      ${isMaking && html`<${NewBot} view=${view} onClose=${() => setMaking(false)} />`}
      ${leaving && html`<${DeleteBot} bot=${leaving} onClose=${() => setLeaving(null)} />`}
    </div>`;
}

function Header({ view, bot, compact, open, onMake, onDelete, onSidebar, children }) {
  const [showsBots, setShowsBots] = useState(false);
  const picker = useRef(), phase = view.phase.is;
  const showsLevel = view.isHandsFree || phase === "dictating" || phase === "listening";
  const isTalking = view.lines.length > 0 || view.isHandsFree || view.isDictating;
  useEffect(() => setShowsBots(open === "bots"), []);

  return html`
    <header data-tauri-drag-region>
      <button class="tool toggle" aria-label="Toggle Sidebar" title="Toggle Sidebar" onClick=${onSidebar}><${Icon} name="sidebar" size=${17} /></button>
      <div class="middle-part" data-tauri-drag-region>
        <div class="call" data-tauri-drag-region>
          <button class="picker" ref=${picker} aria-label=${`Switch bots, ${bot.name}, ${view.status}`} aria-haspopup="dialog" title="Switch bots or create a bot" onClick=${() => setShowsBots(true)}>
            ${isTalking && html`<${Face} bot=${bot} mood=${view.mood} size=${compact ? 28 : 32} live />`}
            <span class=${`who ${compact && showsLevel ? "fixed" : ""} ${!compact && view.isHandsFree ? "wide" : ""}`}>
              <strong><${Middle} text=${bot.name} shrinks /></strong>
              ${compact && showsLevel && !view.isMuted
                ? html`<${SoundLevel} bot=${bot} title=${view.status} />`
                : phase !== "ready" && view.isUsable && html`<small><${Middle} text=${view.isMuted && phase === "listening" ? "Muted" : view.status} shrinks /></small>`}
            </span>
            <${Icon} name="down" size=${10} />
          </button>
          ${!compact && showsLevel && html`<${SoundLevel} bot=${bot} title=${view.status} />`}
          ${view.isHandsFree ? html`<span class="pair"><${MuteButton} view=${view} size=${30} /><${HangUpButton} size=${30} /></span>`
            : phase === "listening" ? html`<${Round} size=${30} icon="up" kind="prominent" label="Send Recording" onClick=${() => act("sendRecording")} />`
            : view.isDictating ? null
            : !view.hasMicrophone ? html`<${MicrophoneButton} size=${30} />`
            : html`<button class="start" aria-label="Start Hands-free" title="Start a hands-free call" disabled=${!view.isUsable} onClick=${() => act("startCall")}><${Icon} name="phone" size=${12} />${!compact && "Hands-free"}</button>`}
        </div>
      </div>
      ${children}
      <button class="tool compose" aria-label="New Conversation" title="New Conversation" disabled=${!view.isUsable} onClick=${() => act("newConversation")}><${Icon} name="compose" size=${17} /></button>
      <button class="tool" aria-label="Settings" title="Settings" onClick=${() => openWindow("settings")}><${Icon} name="gear" size=${16.5} /></button>
      <${WindowButtons} />
      ${showsBots && html`<${BotMenu} by=${picker.current} view=${view} onMake=${onMake} onDelete=${onDelete} onClose=${() => setShowsBots(false)} />`}
    </header>`;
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
    ${height >= (ready || isBroken ? 230 : 186) ? html`
      <${Face} bot=${bot} mood=${view.mood} size=${122} live />
      ${ready ? html`<h1>How can I help?</h1>
          <p class="hint">${!view.hasMicrophone ? "Type a message or attach an image" : view.hasHotkey ? html`Hold <${HotkeyLabel} keys=${view.shortcut} /> to talk from anywhere` : "Pick a hotkey in settings to talk from anywhere"}</p>`
        : isBroken ? html`<h2>Couldn’t start ${bot.name}</h2><p class="selectable">${view.status}</p>`
        : html`<h3 role="status">${view.status}</h3>`}`
    : height >= 74 && html`<div class="short"><${Face} bot=${bot} mood=${view.mood} size=${50} live /><span class="selectable">${view.status}</span></div>`}
  </div>`;
}

function Transcript({ view, bot }) {
  const place = useRef(), isAtEnd = useRef(true);
  const follow = () => {
    if (isAtEnd.current) place.current.scrollTop = place.current.scrollHeight;
  };
  // Pictures and the size of the window change the height too.
  useLayoutEffect(() => {
    const watcher = new ResizeObserver(follow);
    watcher.observe(place.current);
    watcher.observe(place.current.firstElementChild);
    return () => watcher.disconnect();
  }, []);
  const scroll = ({ target }) => (isAtEnd.current = target.scrollHeight - target.scrollTop - target.clientHeight < 12);

  return html`<div class="transcript" ref=${place} onScroll=${scroll} tabindex="-1">
    <div role="log">
      ${view.lines.map((line) => html`<${Line} key=${line.id} line=${line} bot=${bot} />`)}
      ${view.phase.is === "thinking" && !view.draft.isSending && html`<div class="thinking"><${Icon} name="dots" size=${15} />Thinking…</div>`}
    </div>
  </div>`;
}

function Line({ line, bot }) {
  const images = line.images.length ? html`<${Images} images=${line.images} />`
    : line.imageCount > 0 && html`<div class="image-count"><${Icon} name="photo" size=${12} />${line.imageCount === 1 ? "1 image attached" : `${line.imageCount} images attached`}</div>`;
  if (line.isUser) return html`<div class="line mine">${images}${line.text && html`<p aria-label=${`You, ${line.text}`}>${line.text}</p>`}</div>`;
  if (line.isNote) return html`<div class="line note"><${Icon} name="note" size=${13} /><div><p>${line.text}</p>${images}</div></div>`;
  return html`<div class="line"><${Face} bot=${bot} size=${31} still /><p aria-label=${`${bot.name}, ${line.text}`}>${line.text}</p></div>`;
}

// Clicking a button leaves the cursor in the message, and closing a menu brings it back there.
addEventListener("mousedown", (event) => event.target.closest("button") && event.preventDefault());

start(Main);
