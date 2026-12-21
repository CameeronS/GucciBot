import { html } from "./preact.js";
import { act } from "./app.js";
import { PromptLabel, Shown } from "./parts.js";

export function Notion({ request }) {
  const decide = (approve) => act("decideNotion", { id: request.id, approve });
  return html`<section class="approval" aria-label="Notion change">
    <${PromptLabel} icon="compose">Review change<//>
    <div class="asking"><strong>${request.check_first
      ? "A previous change may have gone through. Check Notion first. Cancel if the change is already there."
      : "Allow this change in Notion?"}</strong></div>
    <pre class="input selectable"><${Shown} text=${request.preview} /></pre>
    <div class="answers">
      <button class="push large" onClick=${() => decide(false)}>Cancel</button>
      <button class="push large default" onClick=${() => decide(true)}>${request.check_first ? "I checked, continue" : "Approve once"}</button>
    </div>
  </section>`;
}
