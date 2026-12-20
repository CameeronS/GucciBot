import { html, useEffect, useRef, useState } from "./preact.js";
import { importSkill, setSkill, skillConnections } from "./app.js";
import { Icon } from "./icons.js";

export function SkillConnections({ bot, runner, team, onClose }) {
  const [list, setList] = useState(null), [open, show] = useState(!!window.demo?.connections);
  const heading = useRef();
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const refresh = async (change) => {
    setBusy(true);
    setError("");
    try {
      if (change === "import") {
        if (await importSkill(bot.id)) onClose();
        return;
      }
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
        <div class="row"><strong>Only ${bot.name}</strong>
          <button class="link" disabled=${busy} onClick=${() => refresh("import")}>Import SKILL.md…</button>
        </div>
        <p class="row about">Ask ${bot.name} to save a workflow as a skill. Review the instructions and choose Approve. Type / in chat or a Round to run it.</p>
        ${list.owned.map((item) => skill(item, true))}
        <div class="row"><strong>Private skills</strong></div>
        <p class="row about">All your bots share this library. These switches apply only to ${bot.name}.</p>
        ${list.private.length ? list.private.map((item) => skill(item, false)) : html`
          <p class="row about">Install a skill for your local runner and select it under “Run bots with”.</p>`}
      `}
    </section>`;
}
