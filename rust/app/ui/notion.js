import { html } from "./preact.js";
import { act } from "./app.js";
import { PromptLabel, Shown } from "./parts.js";

export function Notion({ request }) {
  const decide = (approve) => act("decideNotion", { id: request.id, approve });
  const preview = html`<pre class="input selectable"><${Shown} text=${request.preview} /></pre>`;
  if (request.pages) return html`<section class="approval question" aria-label="Notion page">
    <${PromptLabel} icon="edit">Choose a page<//>
    <div class="asking"><span>Several pages have this title.</span></div>
    <p class="text">Which page should this go to?</p>
    ${preview}
    <div class="options" role="group" aria-label="Pages">
      ${request.pages.map(({ id, place, link }) => html`<button key=${id} class="option" onClick=${() => act("chooseNotionPage", { id: request.id, page: id })}>
        <span class="choice"><span><${Shown} text=${place} /><small>${link}</small></span></span>
      </button>`)}
    </div>
    <div class="answers">
      <small>You review the change next.</small>
      <button class="push large" onClick=${() => decide(false)}>Cancel</button>
    </div>
  </section>`;
  return html`<section class="approval" aria-label="Notion change">
    <${PromptLabel} icon="edit">Review change<//>
    <div class="asking"><strong>${request.check_first
      ? "A previous change may have gone through. Check Notion first. Cancel if the change is already there."
      : "Allow this change in Notion?"}</strong></div>
    ${preview}
    <div class="answers">
      <button class="push large" onClick=${() => decide(false)}>Cancel</button>
      <button class="push large default" onClick=${() => decide(true)}>${request.check_first ? "I checked, continue" : "Approve once"}</button>
    </div>
  </section>`;
}
