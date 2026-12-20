import { html } from "./preact.js";
import { act } from "./app.js";
import { Shown } from "./parts.js";

export function Notion({ request }) {
  const decide = (approve) => act("decideNotion", { id: request.id, approve });
  return html`<section class="approval" aria-label="Notion change">
    <div class="asking"><strong>Allow this change in Notion?</strong></div>
    <pre class="input selectable"><${Shown} text=${request.preview} /></pre>
    <div class="answers">
      <button class="push large" onClick=${() => decide(false)}>Cancel</button>
      <button class="push large default" onClick=${() => decide(true)}>Approve once</button>
    </div>
  </section>`;
}
