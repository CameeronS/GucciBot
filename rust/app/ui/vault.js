// The Vault: secrets such as API keys and passwords that bots use without seeing them. A value only goes from a
// password field here straight to the system's store, and nothing ever shows it again.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { answerSecret, forgetSecret, saveSecret, vaultNames } from "./app.js";
import { Icon } from "./icons.js";
import { Dialog, isMac, Shown } from "./parts.js";

export const store = isMac ? "Keychain" : "Credential Manager";
const isName = (text) => /^[A-Z][A-Z0-9_]{0,63}$/.test(text);
const problem = (reason) => (typeof reason === "string" ? reason : "Couldn’t reach secure storage.");

/** A secret a bot asked for. Typed or pasted only, and never kept in a draft. The buttons stay off for a moment, so
 * a click meant for something else can't answer it. */
export function SecretCard({ asked, bot }) {
  const field = useRef(), [hasValue, setHasValue] = useState(false), [busy, setBusy] = useState(false), [error, setError] = useState("");
  const [isReady, setReady] = useState(!!window.demo);
  useLayoutEffect(() => {
    const wait = setTimeout(() => setReady(true), 600);
    return () => clearTimeout(wait);
  }, []);
  const answer = async (value) => {
    setBusy(true);
    setError("");
    try {
      await answerSecret(bot.id, asked.name, value);
    } catch (reason) {
      setError(problem(reason));
      setBusy(false);
    }
  };
  const save = (event) => {
    event.preventDefault();
    if (isReady && !busy && hasValue) answer(field.current.value);
  };
  return html`<form class="approval secret" aria-label=${`${bot.name} asks for ${asked.name}`} autocomplete="off" onSubmit=${save}>
    <div class="asking" role="alert"><span><strong>${bot.name}</strong> asks for <strong>${asked.name}</strong></span></div>
    ${asked.why && html`<p><${Shown} text=${asked.why} /></p>`}
    <input ref=${field} type="password" aria-label=${asked.name} autocomplete="off" spellcheck="false" disabled=${busy}
      placeholder=${`Type or paste ${asked.name}`} onInput=${(event) => setHasValue(!!event.target.value)} />
    <small>It’s kept in ${store}. ${bot.name} never sees it, and each use asks you first.</small>
    ${error && html`<small class="trouble" role="alert">${error}</small>`}
    <div class="answers">
      <button type="button" class="push large" disabled=${busy} onClick=${() => answer(null)}>Cancel</button>
      <button class="push large default" disabled=${!isReady || busy || !hasValue}>Save securely</button>
    </div>
  </form>`;
}

/** Settings → Vault. Names only: a value can be replaced or forgotten, never shown. */
export function VaultSettings() {
  const [names, setNames] = useState(null), [editing, setEditing] = useState(null), [forgetting, setForgetting] = useState(null);
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const change = async (work) => {
    setBusy(true);
    setError("");
    try {
      setNames(await work());
      setEditing(null);
    } catch (reason) {
      setError(problem(reason));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { change(vaultNames); }, []);
  const edit = (name) => {
    setError("");
    setEditing(name);
  };
  const form = (name) => html`<${SecretForm} key=${name ?? "new"} name=${name} busy=${busy} error=${error} onCancel=${() => edit(null)}
    onSave=${(name, value) => change(() => saveSecret(name, value))} />`;
  const add = html`<button class="primary" disabled=${busy || editing !== null} onClick=${() => edit("")}>
    <${Icon} name="plus" size=${13} line=${2} />Add secret
  </button>`;
  return html`
    <section class="vault">
      <div class="vault-head">
        <h3><${Icon} name="lock" size=${13} />Secrets${names?.length > 0 && html`<span>${names.length}</span>`}</h3>
        ${names?.length > 0 && editing !== "" && add}
      </div>
      ${names === null && !error && html`<div class="row" role="status">Loading secrets…</div>`}
      ${error && editing === null && html`<div class="provider-error" role="alert">
        <span>${error}</span><button class="link" onClick=${() => change(vaultNames)}>Reload</button>
      </div>`}
      ${editing === "" ? form(null) : names?.length === 0 && html`
        <div class="vault-empty">
          <${Icon} name="key" size=${25} />
          <h4>No secrets yet</h4>
          <p>Add an API key or password for bots to use without seeing its value.</p>
          ${add}
        </div>`}
      ${names?.map((name) => editing === name ? form(name) : html`<div class="row" key=${name} role="group" aria-label=${name}>
        <${Icon} name="key" size=${12} /><code>${name}</code>
        <button class="link" disabled=${busy || editing !== null} onClick=${() => edit(name)}>Replace</button>
        <button class="link danger" disabled=${busy || editing !== null} onClick=${() => setForgetting(name)}>Forget…</button>
      </div>`)}
    </section>
    <div class="vault-info">
      <h4>Stored in ${store}</h4>
      <p>You can replace or forget secrets on this ${isMac ? "Mac" : "computer"}. You can’t view a value once you save it.</p>
      <h4>You approve each use</h4>
      <p>Bots on this computer that run with Claude Code or Codex can request a secret. Bots on a team can’t use secrets.</p>
    </div>
    ${forgetting && html`<${Dialog} label=${`Forget ${forgetting}?`} role="alertdialog" onClose=${() => setForgetting(null)}>
      <div class="alert">
        <h4>Forget ${forgetting}?</h4>
        <p>Bots can’t use it any more. To use it again, you’ll have to enter it again.</p>
        <button class="push large danger" onClick=${() => { const name = forgetting; setForgetting(null); change(() => forgetSecret(name)); }}>Forget</button>
        <button class="push large" autofocus onClick=${() => setForgetting(null)}>Cancel</button>
      </div>
    </${Dialog}>`}`;
}

/** Adds a secret, or replaces the value of `name`. The value isn't kept here once it's sent. */
function SecretForm({ name, busy, error, onSave, onCancel }) {
  const [newName, setNewName] = useState(name ?? ""), [hasValue, setHasValue] = useState(false), value = useRef(), first = useRef();
  useLayoutEffect(() => (first.current ?? value.current).focus(), []);
  const submit = (event) => {
    event.preventDefault();
    if (!busy && hasValue && isName(newName)) onSave(newName, value.current.value);
  };
  const isWrong = newName !== "" && !isName(newName);
  return html`<form class="credentials" autocomplete="off" onSubmit=${submit}>
    ${name == null && html`<label class="entry">Name
      <input ref=${first} value=${newName} autocomplete="off" autocapitalize="characters" spellcheck="false" disabled=${busy}
        placeholder="Such as GITHUB_TOKEN" aria-invalid=${isWrong} onInput=${(event) => setNewName(event.target.value.toUpperCase())} />
    </label>`}
    ${isWrong && html`<p role="alert">Start with a letter. Use up to 64 capital letters, digits or underscores.</p>`}
    <label class="entry">${name == null ? "Value" : `New value for ${name}`}
      <input ref=${value} type="password" autocomplete="off" spellcheck="false" disabled=${busy}
        onInput=${(event) => setHasValue(!!event.target.value)} />
    </label>
    ${error && html`<div class="provider-error" role="alert">${error}</div>`}
    <div>
      <button type="button" class="link" disabled=${busy} onClick=${onCancel}>Cancel</button>
      <button class="primary" disabled=${busy || !hasValue || !isName(newName)}>${busy ? "Saving…" : "Save securely"}</button>
    </div>
  </form>`;
}
