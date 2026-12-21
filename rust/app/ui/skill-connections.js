import { html, useEffect, useRef, useState } from "./preact.js";
import { importSkill, setSkill, skillConnections } from "./app.js";
import { Icon } from "./icons.js";
import { Dialog, Glide } from "./parts.js";
import { rankSkills } from "./skill-search.js";

export function SkillConnections({ bot, runner, team, onClose }) {
  const [list, setList] = useState(null), [open, show] = useState(false);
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
  const warning = error && html`<div class="row trouble" role="alert"><span>${error}</span><button class="link" onClick=${() => refresh()}>Retry</button></div>`;
  return html`
    <section>
      <h3 id="settings-apps" tabindex="-1"><${Icon} name="skills" size=${13} />Skills</h3>
      <div class="row settings-card">
        <span>Skills for ${bot.name}</span>
        ${list && html`<button class="push" aria-haspopup="dialog" disabled=${busy} onClick=${() => { show(true); refresh(); }}>
          ${list.enabled.length} connected<${Icon} name="chevron" size=${11} />
        </button>`}
        ${!list && busy && html`<span class="value" role="status">Loading skills…</span>`}
      </div>
      ${!open && warning}
      ${open && html`<${Manager} bot=${bot} list=${list} busy=${busy} refresh=${refresh} warning=${warning} close=${() => show(false)} />`}
    </section>`;
}

function Manager({ bot, list, busy, refresh, warning, close }) {
  const search = useRef();
  const [filter, setFilter] = useState("");
  const [scope, setScope] = useState("All");
  const [creating, setCreating] = useState(false);
  const query = filter.trim().replace(/^\//, "").toLowerCase().normalize("NFC");
  const enabled = new Set(list.enabled);
  const matches = (skills) => rankSkills(skills, query).filter(({ skill }) => scope !== "Enabled" || enabled.has(skill.name));
  const owned = matches(list.owned);
  const shared = scope === "Local" ? [] : matches(list.private);
  const empty = list && !list.owned.length && !list.private.length;
  const row = ({ name, description }, local) => html`
    <label key=${name} class="skill-connection">
      <span class=${local ? "skill-tile" : "skill-tile shared"}><${Icon} name=${local ? "task" : "cube"} size=${14} /></span>
      <span class="skill-copy" title=${description}>/${name}<small>${description}</small></span>
      <input type="checkbox" role="switch" aria-label=${`/${name}`} checked=${enabled.has(name)}
        disabled=${busy} onChange=${(event) => refresh({ name, on: event.target.checked })} />
    </label>`;
  return html`
    <${Dialog} class="sheet skill-manager" label=${`Skills for ${bot.name}`} onClose=${close}>
      <div class="skill-title">
        <strong>Skills</strong>
        <button class="link" disabled=${busy} onClick=${() => refresh("import")}>Import SKILL.md…</button>
        <button class="tool" aria-label="Close Skills" onClick=${close}><${Icon} name="cross" size=${13} /></button>
      </div>
      ${!empty && html`<div class="skill-tools">
        <div class="segments" role="radiogroup" aria-label="Filter skills">
          ${["All", "Local", "Enabled"].map((item) => html`
            <label><input type="radio" name="skill-scope" checked=${scope === item} onChange=${() => setScope(item)} /><span>${item}</span></label>`)}
          <${Glide} to=":checked + span" />
        </div>
        <button class="push" aria-expanded=${creating} onClick=${() => setCreating(!creating)}>How to create</button>
      </div>
      <div class="skill-filter">
        <${Icon} name="search" size=${13} />
        <input ref=${search} aria-label="Search skills" placeholder="Search skills by name or description" value=${filter}
          onInput=${(event) => setFilter(event.target.value)} />
        ${filter && html`<button class="link" onClick=${() => { setFilter(""); search.current.focus(); }}>Clear</button>`}
      </div>`}
      ${warning}
      <div class="skill-results" key=${scope + query}>
        ${(owned.length || empty) ? html`
          <h4>Only ${bot.name}</h4>
        ` : null}
        ${(creating || empty) && html`<p class="skill-help"><${Icon} name="info" size=${12} /><span>Ask ${bot.name} in chat to save a workflow as a skill. Review the instructions and choose Approve. Type / in chat or a Round to run it.</span></p>`}
        ${owned.map(({ skill }) => row(skill, true))}
        ${(shared.length || (empty && scope === "All")) ? html`
          <h4>Private skills · Switches apply only to ${bot.name}</h4>
          ${shared.length ? shared.map(({ skill }) => row(skill, false)) : html`<p>Install a skill for your local runner to share it across bots.</p>`}` : null}
        ${list && !empty && !owned.length && !shared.length && html`<p role="status">${query ? "No matching skills." : `No ${scope.toLowerCase()} skills for ${bot.name}.`}</p>`}
      </div>
    </${Dialog}>`;
}
