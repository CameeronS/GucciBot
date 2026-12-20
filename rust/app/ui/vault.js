// The Vault: secrets such as API keys and passwords that bots use without seeing them. A value only goes from a
// password field here straight to the system's store, and nothing ever shows it again.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { answerSecret, forgetSecret, saveSecret, vaultNames } from "./app.js";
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
  useEffect(() => {
    vaultNames().then(setNames, (reason) => {
      setNames([]);
      setError(problem(reason));
    });
  }, []);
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
  const form = (name) => html`<${SecretForm} key=${name ?? "new"} name=${name} busy=${busy} onCancel=${() => setEditing(null)}
    onSave=${(name, value) => change(() => saveSecret(name, value))} />`;
  return html`
    <h5>Vault</h5>
    <section>
      <div class="row about">Secrets such as API keys and passwords for your bots. They’re kept in ${store} on this ${isMac ? "Mac" : "computer"}, and can’t be shown again.</div>
      ${names?.map((name) => editing === name ? form(name) : html`<div class="row" key=${name}>
        <span class="selectable">${name}</span>
        <span class="pair">
          <button class="link" disabled=${busy || editing !== null} onClick=${() => setEditing(name)}>Replace</button>
          <button class="link danger" disabled=${busy || editing !== null} onClick=${() => setForgetting(name)}>Forget…</button>
        </span>
      </div>`)}
      ${editing === "" ? form(null) : html`<div class="row"><span>${names?.length === 0 ? "Nothing yet" : ""}</span>
        <button class="push" disabled=${busy || names === null || editing !== null} onClick=${() => setEditing("")}>Add…</button></div>`}
      ${error && html`<div class="provider-error" role="alert"><span>${error}</span></div>`}
      <div class="row about">Every bot here that runs on Claude Code or Codex can use them, apart from bots on a team. Each use asks you first.</div>
    </section>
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
function SecretForm({ name, busy, onSave, onCancel }) {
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
    ${isWrong && html`<p role="alert">Use capital letters, digits and _, starting with a letter.</p>`}
    <label class="entry">${name == null ? "Value" : `New value for ${name}`}
      <input ref=${value} type="password" autocomplete="off" spellcheck="false" disabled=${busy}
        onInput=${(event) => setHasValue(!!event.target.value)} />
    </label>
    <div>
      <button type="button" class="link" disabled=${busy} onClick=${onCancel}>Cancel</button>
      <button class="primary" disabled=${busy || !hasValue || !isName(newName)}>${busy ? "Saving…" : "Save securely"}</button>
    </div>
  </form>`;
}
