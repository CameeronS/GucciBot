// Plugins: everything outside GucciBot that bots can use, each with one button to connect it.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Icon } from "./icons.js";
import { Notice, Shown, Spinner } from "./parts.js";
import { forgetSteps, onlyThere, OnlyThere, Part, Tile } from "./plugin-parts.js";
import { elevenlabs } from "./plugin-elevenlabs.js";
import { gmail, outlook } from "./plugin-mail.js";
import { notion } from "./plugin-notion.js";
import { t3code } from "./plugin-t3code.js";

/** Another plugin is another line here. Each says:
 * - `status(app)`: whether it's `off`, `loading`, `connecting`, `connected` or `broken`, and `what` that means in plain
 *   words. `main` is what its button does when that isn't to connect it, and `hasMore` that there's something to manage.
 *   With `onlyThere` that can only be done on the computer the bots live on, and it says what that is.
 * - `Setup`: the steps to connect it, and `Manage`: its own page.
 * - `cancel(app)`: gives up on the browser.
 * - `forBot(app, bot)`: what one bot may do with it, where that differs.
 *
 * `app` is `{ view, speech, notion }`: everything Rust said. It also has the name of the `home` when that's another computer. */
const plugins = [t3code, notion, gmail, outlook, elevenlabs];
const pluginsOf = (app) => plugins.filter((plugin) => plugin.isThere(app));
export const pluginStatus = (id, app) => plugins.find((it) => it.id === id).status(app);

/** All plugins, or the one the user manages. `setup` opens the steps for one of them. */
export function PluginsPage({ app, open, onOpen, onSetup, onClose }) {
  const { problem } = app.view, one = pluginsOf(app).find((it) => it.id === open), heading = useRef(), last = useRef();
  useLayoutEffect(() => {
    const from = last.current;
    last.current = one?.id;
    if (document.activeElement.closest("dialog")) return;
    // Back on the list, the plugin they came from is where they were.
    const card = !one && from && document.querySelector(`#plugin-${from} .plugin-main`);
    (card || heading.current).focus({ preventScroll: true });
  }, [one?.id]);
  // It can have connected after its steps were closed.
  const connected = pluginsOf(app).filter((plugin) => plugin.status(app).is === "connected").map((plugin) => plugin.id);
  useEffect(() => connected.forEach(forgetSteps), [connected.join()]);
  return html`
    <div class="settings-head">
      ${one && html`<button class="tool plugin-back" aria-label="All plugins" title="All plugins" onClick=${() => onOpen(null)}><${Icon} name="chevron" size=${14} /></button><${Tile} id=${one.id} size=${30} />`}
      <h2 tabindex="-1" ref=${heading}>${one ? one.name : "Plugins"}</h2>
      <button class="tool" aria-label="Close Plugins" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${13} /></button>
      ${!one && html`<p class="plugins-lead">What your bots can use outside GucciBot. Connect only what you want.</p>`}
    </div>
    ${problem && html`<${Notice} text=${problem} dismiss=${() => act("dismissProblem")} />`}
    <div class="scroll" key=${one?.id ?? "all"}><div class="preferences-page">${one
      ? html`<div class="settings-column"><${one.Manage} app=${app} onSetup=${(options = {}) => onSetup({ id: one.id, ...options })} /></div>`
      : html`<ul class="plugin-list">${pluginsOf(app).map((plugin) => html`<${Card} key=${plugin.id} plugin=${plugin} app=${app}
          onManage=${() => onOpen(plugin.id)} onSetup=${(options = {}) => onSetup({ id: plugin.id, ...options })} />`)}</ul>`}</div></div>`;
}

const States = { connected: "check", broken: "warning" };

function Card({ plugin, app, onManage, onSetup }) {
  const { id, name, about } = plugin, now = plugin.status(app), { hasMore, main, setup } = now, only = app.home && now.onlyThere, [error, setError] = useState("");
  const is = error && now.is !== "connected" ? "broken" : now.is, what = is === "broken" && error || now.what;
  const start = main ?? { label: "Connect", setup: {} };
  const run = async () => {
    setError("");
    try {
      await start.run();
    } catch (reason) {
      setError(typeof reason === "string" ? reason : `Couldn’t connect ${name}.`);
    }
  };
  const press = () => is === "connecting" ? plugin.cancel(app) : is === "connected" || start.manages ? onManage() : start.run ? run() : onSetup(start.setup);
  const label = is === "connecting" ? "Cancel" : is === "connected" ? "Manage" : is === "loading" ? "Checking…" : start.label;
  // One button all along, so it keeps the focus while what it does changes.
  return html`<li id=${`plugin-${id}`} class="plugin-card" data-is=${is}>
    <${Tile} id=${id} />
    <div class="plugin-about">
      <h3>${name}</h3>
      <p>${is === "off" && plugin.offer?.(app) || about}</p>
    </div>
    <p class="plugin-status" role="status">${what && html`${is === "connecting" ? html`<${Spinner} size=${14} />` : States[is] && html`<${Icon} name=${States[is]} size=${11} line=${2.2} />`}<span class="selectable"><${Shown} text=${what} /></span>`}</p>
    ${only && html`<${OnlyThere} id=${`only-there-${id}`} home=${app.home} what=${only} />`}
    <div class="plugin-buttons">
      ${is === "connecting" ? (!app.home || setup) && html`<button class="link" aria-label=${`Show the steps for ${name}`} onClick=${() => onSetup(setup)}>Show steps</button>`
        : is !== "connected" && hasMore && html`<button class="link" aria-label=${`Manage ${name}`} onClick=${onManage}>Manage</button>`}
      <button class=${is === "off" || is === "broken" ? "push default plugin-main" : "push plugin-main"} aria-label=${`${label} ${name}`} title=${only ? onlyThere(app.home, only) : null} aria-describedby=${only ? `only-there-${id}` : null} disabled=${!!only || is === "loading" || is === "off" && plugin.isOff?.(app)} onClick=${press}>${label}</button>
    </div>
  </li>`;
}

/** The steps to connect one, over whatever page is open. */
export function PluginSetup({ app, setup: { id, ...options }, onClose, onManage }) {
  const { Setup } = plugins.find((it) => it.id === id);
  return html`<${Setup} app=${app} options=${options} onClose=${onClose} onManage=${() => { onClose(); onManage(id); }} />`;
}

/** The way there from App settings. */
export const PluginsEntry = ({ app, onOpen }) => html`
  <div class="row plugins-entry">
    <span><span class="plugin-tiles" aria-hidden="true">${pluginsOf(app).map(({ id }) => html`<${Tile} key=${id} id=${id} size=${26} />`)}</span>
      <small>T3 Code and your other computers, Notion, Gmail, Outlook and ElevenLabs.</small></span>
    <button class="push" onClick=${() => onOpen(null)}>Open Plugins<${Icon} name="chevron" size=${10} /></button>
  </div>`;

/** What one bot may use, in its Bot Profile. */
export const BotPlugins = ({ app, bot, onOpen }) => html`
  <${Part} icon="plug" title="Plugins">
    ${pluginsOf(app).filter((plugin) => plugin.forBot).map((plugin) => {
      const { value, isOn } = plugin.forBot(app, bot);
      return html`<div class="row plugin-bot" key=${plugin.id} role="group" aria-label=${plugin.name}>
        <${Tile} id=${plugin.id} size=${28} /><span>${plugin.name}</span>
        <span class=${isOn ? "connected" : "value"}>${isOn && html`<${Icon} name="done" size=${13} />`}${value}</span>
        <button class="push" aria-label=${`Manage ${plugin.name}`} onClick=${() => onOpen(plugin.id)}>Manage</button>
      </div>`;
    })}
  </${Part}>`;
