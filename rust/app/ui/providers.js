// What runs the bots: choosing it at the first start, and signing in to it.
import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { act, copy, openLink, usePlace } from "./app.js";
import { Icon } from "./icons.js";
import { runners, Turning, useSend } from "./parts.js";
import { SearchChoice } from "./search-choice.js";

const installs = { claude: "https://claude.com/claude-code", codex: "https://github.com/openai/codex" };

/** Where the runner the user chose stands, while they have to sign in to it. */
export const signInOf = ({ agents }) => agents?.providers.find((it) => it.runner === agents.runner && ["signedOut", "signingIn"].includes(it.is));

/** Signs in, or gives up on it. It stays the same button, so it keeps the focus. */
export const SignInButton = ({ provider: { runner, is }, kind = "" }) => html`
  <button type="button" class=${`push ${is === "signedOut" ? kind : ""}`} aria-label=${`${is === "signedOut" ? "Sign in to" : "Cancel signing in to"} ${runners[runner]}`}
    onClick=${() => act(is === "signedOut" ? "signIn" : "cancelSignIn", { runner })}>${is === "signedOut" ? "Sign in" : "Cancel"}</button>`;

/** The way on for a user whose browser didn't open, with a field for the code that the page can give them. */
export function SignInHelp({ provider: { runner, page, takesCode } }) {
  const [open, setOpen] = useState(window.demo?.open === "signInHelp"), [sent, setSent] = useState(false), give = useSend();
  if (!page) return null;
  const send = (event) => {
    event.preventDefault();
    const form = event.target;
    give(() => act("giveCode", { runner, code: new FormData(form).get("code") }), () => {
      form.reset();
      setSent(true);
    });
  };
  return html`<div class="sign-in-help">
    <button type="button" class="link" aria-expanded=${open} onClick=${() => setOpen(!open)}>Browser didn’t open?</button>
    ${open && html`
      <div class="page-links">
        <button type="button" class="push" onClick=${() => openLink(page)}><${Icon} name="external" size=${11} />Open the page</button>
        <button type="button" class="push" onClick=${() => copy(page)}><${Icon} name="copy" size=${11} />Copy the link</button>
      </div>
      ${takesCode && html`<form autocomplete="off" onSubmit=${send}>
        <label class="entry">Got a code there? Paste it here
          <input name="code" type="password" autocomplete="off" spellcheck="false" required pattern=".+#.+" title="Copy the whole code, with the # in the middle." />
        </label>
        <button class="push">Continue</button>
      </form>
      <p role="status">${sent && "Checking the code…"}</p>`}`}
  </div>`;
}

const states = {
  checking: () => "Checking…",
  missing: () => "Not installed",
  signedOut: ({ problem }) => problem ?? "Not signed in",
  signingIn: ({ page }) => page ? "Continue in your browser." : "Opening your browser…",
  ready: ({ name, runner }) => ["Ready", name.replace(runners[runner], "").trim()].filter(Boolean).join(" · "),
  trouble: ({ problem }) => problem,
};

function Provider({ provider, isChosen, onChoose }) {
  const { runner, is } = provider, radio = useRef(), signedIn = useRef(false);
  // The button they signed in with is gone, and the focus with it.
  useLayoutEffect(() => {
    if (is === "signingIn") signedIn.current = true;
    if (is !== "ready" || !signedIn.current) return;
    signedIn.current = false;
    if (document.activeElement === document.body) radio.current.focus({ preventScroll: true });
  }, [is]);
  return html`<div class="provider-row" data-is=${is}>
    <label>
      <input ref=${radio} type="radio" name="provider" value=${runner} checked=${isChosen} disabled=${is !== "ready"} onChange=${onChoose} />
      <span><strong>${runners[runner]}</strong>
        <small role="status" data-problem=${provider.problem ? "" : null}>${["checking", "signingIn"].includes(is) && html`<${Turning} />`}<span>${states[is](provider)}</span></small></span>
    </label>
    ${["signedOut", "signingIn"].includes(is) ? html`<${SignInButton} provider=${provider} />`
      : is === "missing" && html`<button type="button" class="push" aria-label=${`Install ${runners[runner]}`} onClick=${() => openLink(installs[runner])}>Install<${Icon} name="external" size=${11} /></button>`}
    ${is === "signingIn" && html`<${SignInHelp} provider=${provider} />`}
  </div>`;
}

/** The first start: what runs the bots, and the model to begin with. `before` is the way back, when it's not the first
 * thing the user was asked. */
export function ChooseProvider({ providers, before }) {
  const heading = useRef(), place = usePlace(), isHere = place === "this computer";
  useLayoutEffect(() => { if (before) heading.current.focus({ preventScroll: true }); }, []);
  const [picked, pick] = useState(null), [models, setModels] = useState({});
  const ready = providers.filter((it) => it.is === "ready"), isChecking = providers.some((it) => it.is === "checking");
  const chosen = ready.find((it) => it.runner === picked) ?? ready[0];
  // The first in the list, until all are known. Then one that gets ready later doesn't take over.
  useLayoutEffect(() => { if (chosen && !isChecking) pick(chosen.runner); }, [chosen?.runner, isChecking]);
  const offered = chosen?.models.map((model) => ({ value: model.id, label: model.name, detail: model.provider })) ?? [];
  const model = offered.find((it) => it.value === models[chosen.runner])?.value ?? chosen?.model;
  return html`<div class="choosing"><div>
    ${before}
    <h1 tabindex="-1" ref=${heading}>Choose a provider</h1>
    <p>Your bots${isHere ? "" : html` on <b>${place}</b>`} think with it, using your own account.</p>
    <div class="providers" role="radiogroup" aria-label="Provider">
      ${providers.map((it) => html`<${Provider} key=${it.runner} provider=${it} isChosen=${it === chosen} onChoose=${() => pick(it.runner)} />`)}
    </div>
    ${ready.length < providers.length && html`<p class="look-again">Just installed one? <button type="button" class="link" disabled=${isChecking} onClick=${() => act("checkAgents")}>Check again</button>
      ${providers.some((it) => it.is === "missing") && " If it isn’t found, reopen\u00a0GucciBot."}</p>`}
    ${chosen && html`<div class="starting-model"><span>Starting model</span>
      <${SearchChoice} key=${chosen.runner} label="Starting model" value=${model} items=${offered}
        onChange=${(id) => setModels({ ...models, [chosen.runner]: id })} /></div>`}
    <div class="begin">
      <p>You can change both later in\u00a0Settings.</p>
      <button class="primary" disabled=${!chosen} onClick=${() => act("startWith", { runner: chosen.runner, model })}>Start</button>
    </div>
  </div></div>`;
}
