import { html, useEffect, useRef, useState } from "./preact.js";
import { setSkill, skillConnections } from "./app.js";
import { Icon } from "./icons.js";

export function SkillConnections({ bot, runner, team }) {
  const [list, setList] = useState(null), [open, show] = useState(!!window.demo?.connections);
  const heading = useRef();
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const refresh = async (change) => {
    setBusy(true);
    setError("");
    try {
      if (change) await setSkill(bot.id, change.name, change.on);
      setList(await skillConnections(bot.id));
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "Couldn’t load skills.");
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { refresh(); }, [bot.id, runner, team]);
  useEffect(() => { if (open && list) heading.current.scrollIntoView({ block: "start" }); }, [open, !!list]);
  const skill = ({ name, description }, owned) => html`
    <label key=${name} class="row skill-connection">
      <span title=${description}>/${name}<small>${description}</small></span>
      ${owned ? html`<${Icon} name="done" size=${13} />` : html`
        <input type="checkbox" role="switch" aria-label=${`/${name}`} checked=${list.enabled.includes(name)}
          disabled=${busy} onChange=${(event) => refresh({ name, on: event.target.checked })} />`}
    </label>`;
  return html`
    <section>
      <h3 ref=${heading} id="settings-apps" tabindex="-1"><${Icon} name="plug" size=${13} />Connect apps</h3>
      <div class="row">
        <span>Skills for ${bot.name}</span>
        ${list && html`<button class="push" aria-expanded=${open} onClick=${() => { show(!open); if (!open) refresh(); }}>
          ${list.enabled.length + list.owned.length} connected <${Icon} name=${open ? "up" : "down"} size=${11} />
        </button>`}
        ${!list && busy && html`<span role="status">Loading skills…</span>`}
      </div>
      ${error && html`<div class="row trouble" role="alert"><span>${error}</span><button class="link" onClick=${() => refresh()}>Retry</button></div>`}
      ${open && list && html`
        ${(team || list.owned.length > 0) && html`
          <div class="row"><strong>Only ${bot.name}</strong></div>
          <p class="row about">${team ? "Ask this bot to save a workflow as its skill. Type / in chat or a Round to use it." : "These skills stay with this bot even after it leaves a team."}</p>
          ${list.owned.map((item) => skill(item, true))}`}
        <div class="row"><strong>Private skills</strong></div>
        <p class="row about">All your bots share this library. These switches apply only to ${bot.name}.</p>
        ${list.private.length ? list.private.map((item) => skill(item, false)) : html`
          <p class="row about">Ask a bot outside a team to save a workflow, or install a skill for Claude Code or Codex and choose that runner.</p>`}
      `}
    </section>`;
}
