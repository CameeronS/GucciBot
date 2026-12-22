// ElevenLabs: a voice from the user's own account, for all bots.
import { html, useRef, useState } from "./preact.js";
import { act, saveElevenLabs } from "./app.js";
import { Icon } from "./icons.js";
import { Choice, Row, Switch } from "./parts.js";
import { Disconnect, Onboarding, Part, Trouble, useHalfway } from "./plugin-parts.js";
import { store } from "./vault.js";

const models = {
  eleven_flash_v2_5: "Flash v2.5 · Fast",
  eleven_multilingual_v2: "Multilingual v2 · Natural",
  eleven_v3: "Eleven v3 · Expressive",
};
const formats = { mp3: "44.1 kHz · MP3", pcm: "24 kHz · PCM" };
const words = (reason) => (typeof reason === "string" ? reason : "Couldn’t save ElevenLabs settings.");

/** Everything but what changes stays as it is. */
const save = ({ enabled, voiceId }, changes) => saveElevenLabs({ enabled, voiceId, apiKey: null, ...changes });

function status({ speech }) {
  if (!speech) return { is: "loading" };
  const { enabled, hasKey, voiceId, problem } = speech;
  if (problem) return { is: "broken", what: `${problem} Bots use their local voices until then.`, hasMore: hasKey,
    main: hasKey ? { label: "Try again", run: () => save(speech, { enabled: true }) } : { label: "Set up again", setup: {} } };
  if (enabled) return { is: "connected", what: `Voice ${voiceId}` };
  return hasKey ? { is: "off", what: "Turned off. Your key is still saved.", hasMore: true, main: { label: "Turn on", run: () => save(speech, { enabled: true }) } } : { is: "off" };
}

/** An API key starts like this. In the field for the voice it would end up in plain settings. */
const isVoice = (text) => /^[A-Za-z0-9_-]{1,128}$/.test(text) && !text.startsWith("sk_");

function TestVoice({ app, isLarge }) {
  const isReady = app.view.phase.is === "ready";
  return html`<button type="button" class=${isLarge ? "push large" : "push"} disabled=${!isReady} title=${isReady ? "Plays a short sample" : "Finish your current conversation first"}
    onClick=${() => act("previewVoice")}><${Icon} name="play" size=${10} />Test voice</button>`;
}

function Setup({ app, onClose }) {
  const { enabled, hasKey, voiceId = "" } = app.speech ?? {}, [isChange] = useState(!!hasKey);
  const [isBusy, setBusy] = useState(false), [error, setError] = useState(""), [done, setDone] = useState(null), key = useRef();
  const [so, keep] = useHalfway("elevenlabs", { at: 0, voice: voiceId }, !!done), go = (at) => keep({ at });
  const [voice, setVoice] = useState(so.voice), [hasInput, setHasInput] = useState(false), id = voice.trim(), isWrong = id && !isVoice(id);
  // What isn't a voice can be the key, which isn't kept.
  const type = (text) => {
    setVoice(text);
    keep({ voice: isVoice(text.trim()) ? text : "" });
  };
  const connect = async () => {
    // Another voice or key doesn't turn on what the user turned off.
    const apiKey = key.current.value.trim() || null, turnsOn = !hasKey || enabled;
    setBusy(true);
    setError("");
    try {
      await saveElevenLabs({ enabled: turnsOn, apiKey, voiceId: id });
      key.current.value = "";
      setDone({ isOn: turnsOn });
    } catch (reason) {
      setError(words(reason));
    } finally {
      setBusy(false);
    }
  };
  const steps = [
    { heading: "Pick a voice", isReady: isVoice(id), open: { label: "Open the voice library", address: "https://elevenlabs.io/app/voice-library" },
      body: html`<p>All your bots will speak with it. Find one you like, open its menu and choose <b>Copy voice ID</b>.</p>`,
      then: html`<label class="entry">Voice ID
          <input name="voice" value=${voice} autocomplete="off" autocapitalize="off" spellcheck="false" aria-invalid=${isWrong ? "true" : null} placeholder="21m00Tcm4TlvDq8ikWAM" onInput=${(event) => type(event.target.value)} />
        </label>
        ${isWrong && html`<p class="onboard-check" data-is="wrong" role="status">${id.startsWith("sk_") ? "That’s an API key. It goes on the next step." : "A voice ID only has letters, digits, dashes and underscores."}</p>`}` },
    { heading: hasKey ? "Your API key" : "Add your API key", next: isBusy ? "Saving…" : hasKey ? "Save" : "Save and turn on", isReady: hasInput || hasKey, isBusy, run: connect, trouble: error,
      open: { label: "Open API keys", address: "https://elevenlabs.io/app/settings/api-keys" },
      body: html`<p>${hasKey ? "Leave this empty to keep the key you have." : html`Create a key that may use <b>Text to Speech</b>, and paste it here.`} It stays in ${store}.</p>`,
      then: html`<label class="entry">API key
          <input ref=${key} name="key" type="password" autocomplete="off" spellcheck="false" disabled=${isBusy} placeholder=${hasKey ? "Saved. Type to replace it" : "sk_…"} onInput=${(event) => setHasInput(!!event.target.value.trim())} />
        </label>
        <p>What bots say out loud goes to ElevenLabs and counts toward your plan there. Your microphone never does.</p>` },
  ];
  const { problem } = app.speech ?? {};
  return html`<${Onboarding} id="elevenlabs" title=${isChange ? "Change the voice or key" : "Connect ElevenLabs"} steps=${steps} at=${so.at} go=${go} onClose=${onClose}
    done=${done && !done.isOn ? { heading: "Saved, and still off", about: html`Your bots keep their local voices. Turn on ElevenLabs when you want them to speak with the voice <strong class="selectable">${id}</strong>.` }
      : done && { heading: "ElevenLabs is on", about: html`Your bots speak with the voice <strong class="selectable">${id}</strong>.`,
      body: html`<${Trouble} text=${problem} />`, more: html`<${TestVoice} app=${app} isLarge />` }} />`;
}

function Manage({ app, onSetup }) {
  const { speech, view } = app, [isBusy, setBusy] = useState(false), [error, setError] = useState("");
  if (!speech) return null;
  const { enabled, hasKey, voiceId, problem, playback = { model: "eleven_flash_v2_5", format: "mp3" } } = speech;
  const change = async (changes) => {
    setBusy(true);
    setError("");
    try {
      await (changes ? save(speech, changes) : saveElevenLabs(null));
    } catch (reason) {
      setError(words(reason));
    } finally {
      setBusy(false);
    }
  };
  const choose = (label, field, choices) => html`
    <${Choice} label=${label} value=${playback[field]} shown=${choices[playback[field]]} disabled=${isBusy || view.phase.is !== "ready"}
      onChange=${(value) => change({ playback: { ...playback, [field]: value } })}>
      ${Object.entries(choices).map(([id, name]) => html`<option value=${id}>${name}</option>`)}
    </${Choice}>`;
  const trouble = html`<${Trouble} text=${error || problem && `${problem} Bots use their local voices until then.`}>
    ${!error && problem && hasKey && html`<button class="push" disabled=${isBusy} onClick=${() => change({ enabled: true })}>Try again</button>`}</${Trouble}>`;
  if (!hasKey) return html`<${Part} icon="voice" title="Voice">
    <div class="row"><span>${elevenlabs.about}</span><button class="push default" onClick=${() => onSetup()}>Connect…</button></div>${trouble}
  </${Part}>`;
  return html`
    <${Part} icon="voice" title="Voice">
      <${Switch} label="Use ElevenLabs" help="For all bots. Without it, each one uses its local voice." isOn=${enabled} onChange=${(on) => change({ enabled: on })} />
      ${trouble}
      <${Row} label="Voice ID"><span class="value selectable">${voiceId}</span></${Row}>
      <div class="row plugin-buttons"><button class="push" onClick=${() => onSetup()}>Change voice or key…</button>${enabled && !problem && html`<${TestVoice} app=${app} />`}</div>
    </${Part}>
    ${enabled && html`<${Part} icon="sliders" title="Sound">
      ${choose("ElevenLabs model", "model", models)}
      ${choose("Audio format", "format", formats)}
      <div class="row about">Flash usually answers faster and uses fewer credits.</div>
    </${Part}>`}
    <${Disconnect} name="ElevenLabs" label="Forget key" onYes=${() => change(null)}
      title="Forget your ElevenLabs key?" stops=${`The key and voice ID are removed from this computer. All bots go back to their local voices.`} stays="Your ElevenLabs account and the key itself stay as they are." />`;
}

export const elevenlabs = {
  id: "elevenlabs", name: "ElevenLabs", about: "Let your bots speak with a voice from your ElevenLabs account.",
  isThere: () => true, status, Setup, Manage,
};
