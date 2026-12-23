// The small bar that floats over other apps during a call.
import { html, useLayoutEffect, useState } from "./preact.js";
import { act, closeBar, openBarMenu, openWindow, start, thisWindow } from "./app.js";
import { Face, useTint } from "./face.js";
import { tellAt } from "./failures.js";
import { Icon } from "./icons.js";
import { CantTalk, DictationControls, HangUpButton, MicrophoneButton, Middle, MuteButton, Round, SoundLevel, useEscape } from "./parts.js";

function Bar({ view }) {
  const bot = view.bots.find((it) => it.id === view.current), phase = view.phase.is, name = view.contact?.name ?? bot.name;
  const hears = (phase === "listening" || phase === "dictating") && !view.isMuted;
  // What failed takes the place of what the bot does.
  const [why, setWhy] = useState(""), status = why || view.status;
  useLayoutEffect(() => tellAt(document.body, setWhy), []);
  useTint(bot);
  const isBusy = phase === "thinking" || phase === "speaking";
  useEscape(view.isDictating, () => act("cancelDictation"));
  useEscape(view.isRecording, () => act("cancelRecording"));
  return html`<div class="bar">
    <button class="plain" aria-label=${`Talking to ${name}`} title=${`Talking to ${name}`} aria-haspopup="menu" disabled=${!view.isUsable} onClick=${() => openBarMenu("people")}><${Face} bot=${bot} mood=${view.mood} size=${40} live /></button>
    <div class="activity" role="img" aria-label=${status} title=${why || (view.problem ?? view.status)} onContextMenu=${() => openBarMenu("bar")}>
      <strong><${Middle} text=${name} /></strong>
      ${hears ? html`<${SoundLevel} bot=${bot} />` : html`<small><${Middle} text=${status} /></small>`}
    </div>
    <${Round} size=${32} icon="gear" kind="ghost" label="Settings" onClick=${() => openWindow("settings")} />
    <${Round} size=${32} icon="chat" kind="ghost" label="Open Chat" onClick=${() => openWindow("chat")} />
    ${view.isDictating ? html`<${DictationControls} view=${view} size=${40} />`
      : view.isHandsFree ? html`<${MuteButton} view=${view} size=${40} /><${HangUpButton} size=${40} />`
      : view.cantTalk ? html`
        ${isBusy && html`<${Round} size=${40} icon="stop" label="Stop" onClick=${() => act("stop")} />`}<${CantTalk} why=${view.cantTalk} size=${40} icon="phone" isBusy=${isBusy} />`
      : !view.hasMicrophone && phase === "ready" ? html`<${MicrophoneButton} size=${40} />`
      : html`
        ${isBusy ? html`<${Round} size=${40} icon="stop" label="Stop" onClick=${() => act("stop")} />`
          : phase === "listening" ? html`<${Round} size=${40} icon="up" kind="prominent" label="Send Recording" onClick=${() => act("sendRecording")} />`
          : html`<${Round} size=${40} icon="mic" label="Talk" disabled=${!view.isUsable} onClick=${() => act("talk")} />`}
        ${view.isRecording ? html`<${Round} size=${40} icon="cross" label="Cancel Recording" help="Cancel recording (Esc)" onClick=${() => act("cancelRecording")} />`
          : html`<${Round} size=${40} icon="phone" kind="green" label="Start Hands-free" help="Start a hands-free call" disabled=${!view.isUsable || !view.hasMicrophone} onClick=${() => act("startCall")} />`}`}
    <button class="plain close" aria-label="Hide Bar" title="Hide until the next time you leave GucciBot" disabled=${view.isDictating || view.isRecording} onClick=${closeBar}><${Icon} name="cross" size=${11} /></button>
  </div>`;
}

// Any part of the bar moves it, also a button. A click often slips a little, so it takes four pixels.
let grip = null, isDragging = false;
addEventListener("pointerdown", (event) => {
  isDragging = false;
  grip = event.button === 0 ? { x: event.screenX, y: event.screenY } : null;
});
addEventListener("pointermove", (event) => {
  if (!grip || event.buttons !== 1 || Math.hypot(event.screenX - grip.x, event.screenY - grip.y) < 4) return;
  grip = null;
  isDragging = true;
  thisWindow?.startDragging();
});
// Letting go over the button it started on doesn't press it.
addEventListener("click", (event) => {
  if (!isDragging || !event.detail) return;
  isDragging = false;
  event.preventDefault();
  event.stopPropagation();
}, true);

start(Bar);
