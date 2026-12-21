// The Vault: secrets such as API keys and passwords that bots use without seeing them. A value only goes from a
// password field here straight to the system's store, and nothing ever shows it again.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { answerSecret, forgetSecret, grantDestination, revokeDestination, saveSecret, setVaultLink, vaultGrants, vaultLinks, vaultNames } from "./app.js";
import { useArrivals } from "./arrivals.js";
import { Icon } from "./icons.js";
import { PromptLabel, Dialog, isMac, Shown } from "./parts.js";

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
    <${PromptLabel} icon="key">Secret requested<//>
    <div class="asking" role="alert"><span><strong>${bot.name}</strong> asks for <strong>${asked.name}</strong></span></div>
    ${asked.why && html`<p><${Shown} text=${asked.why} /></p>`}
    <input ref=${field} type="password" aria-label=${asked.name} autocomplete="off" spellcheck="false" disabled=${busy}
      placeholder=${`Type or paste ${asked.name}`} onInput=${(event) => setHasValue(!!event.target.value)} />
    <small>Saved in the Vault (${store}) and linked to ${bot.name} automatically so it can continue right away — no need to visit Bot settings → Vault.</small>
    ${error && html`<small class="trouble" role="alert">${error}</small>`}
    <div class="answers">
      <button type="button" class="push large" disabled=${busy} onClick=${() => answer(null)}>Cancel</button>
      <button class="push large default" disabled=${!isReady || busy || !hasValue}>Save securely</button>
    </div>
  </form>`;
}

/** Bot settings → Vault. Names only: a value can be replaced or forgotten, never shown. */
export function VaultSettings({ bot, team, agents }) {
  const [links, setLinks] = useState(null);
  const local = agents && agents.runner !== "t3Code";
  const mode = bot.computer ?? agents?.computer;
  const [grants, setGrants] = useState(null), [grantError, setGrantError] = useState("");
  const [showForm, setAdding] = useState(window.demo?.name === "vault-grant");
  const adding = team && showForm;
  const [names, setNames] = useState(null), [editing, setEditing] = useState(null), [forgetting, setForgetting] = useState(null);
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const disabled = busy || editing !== null || adding;
  const { place, isNew } = useArrivals(names, "secrets");
  const destinations = async (work) => {
    setBusy(true);
    setGrantError("");
    try {
      setGrants(await (work ? work() : vaultGrants(bot.id)));
      if (work) setAdding(false);
    } catch (reason) {
      setGrantError(problem(reason));
    } finally {
      setBusy(false);
    }
  };
  const toggle = async (name, linked) => {
    setBusy(true);
    setError("");
    try {
      setLinks(await setVaultLink(bot.id, name, linked));
    } catch (reason) {
      setError(problem(reason));
    } finally {
      setBusy(false);
    }
  };
  const change = async (work) => {
    setBusy(true);
    setError("");
    try {
      setNames(await work());
      setEditing(null);
    } catch (reason) {
      setError(problem(reason));
    } finally {
      // Replacing or forgetting a secret revokes all access, even if a later store operation failed.
      if (!bot.away) {
        setLinks(null);
        try {
          setLinks(await vaultLinks(bot.id));
        } catch (reason) {
          setError(problem(reason));
        }
        setGrants(null);
        await destinations();
      }
      setBusy(false);
    }
  };
  useEffect(() => { change(vaultNames); }, [bot.away]);
  const edit = (name) => {
    setError("");
    setEditing(name);
  };
  const form = (name) => html`<${SecretForm} key=${name ?? "new"} name=${name} busy=${busy} error=${error} onCancel=${() => edit(null)}
    onSave=${(name, value) => change(() => saveSecret(name, value))} />`;
  const add = html`<button class="primary" disabled=${disabled} onClick=${() => edit("")}>
    <${Icon} name="plus" size=${13} line=${2} />Add secret
  </button>`;
  return html`
    <div class="settings-column">
      <section class="vault" ref=${place}>
        <div class="vault-head">
          <h3><${Icon} name="lock" size=${13} />Secrets${names?.length > 0 && html`<span>${names.length}</span>`}</h3>
          ${names?.length > 0 && editing !== "" && add}
        </div>
        ${names?.length > 0 && html`<p class="row about">${bot.away ? `Manage links on ${bot.name}’s home computer.`
          : team ? "Team bots can only use approved read-only requests."
          : `Link a secret for ${bot.name}’s chats and Rounds. With Full access, any of ${bot.name}’s commands can send it to a service without asking.`}</p>`}
        ${names === null && !error && html`<div class="row vault-loading" role="status">Loading secrets…</div>`}
        ${error && editing === null && html`<div class="provider-error" role="alert">
          <span>${error}</span><button class="link" disabled=${disabled} onClick=${() => change(vaultNames)}>Reload</button>
        </div>`}
        ${editing === "" ? form(null) : names?.length === 0 && html`
          <div class="vault-empty">
            <span class="key-tile"><${Icon} name="key" size=${19} /></span>
            <h4>No secrets yet</h4>
            <p>Add an API key or password for bots to use without seeing its value.</p>
            ${add}
          </div>`}
        ${names?.map((name) => {
          const linked = links?.includes(name);
          return editing === name ? form(name) : html`<div class=${`row vault-secret ${linked && !team ? "linked" : ""} ${isNew(name) ? "new-row" : ""}`} key=${name} role="group" aria-label=${name}>
            <span class="key-tile"><${Icon} name="key" size=${12} /></span>
            <div class="vault-name">
              <code>${name}</code>
              <div>
                <button class="link" disabled=${disabled} onClick=${() => edit(name)}>Replace</button>
                <button class="link danger" disabled=${disabled} onClick=${() => setForgetting(name)}>Forget…</button>
              </div>
            </div>
            ${!bot.away && (linked ? html`<div class="vault-linked">
              <span class="connected" role="status"><${Icon} name="check" size=${10.4} line=${2.4} />${team ? "Inactive on team" : `Linked to ${bot.name}`}</span>
              <button class="link" disabled=${disabled} onClick=${() => toggle(name, false)}>Unlink</button>
            </div>` : !team && html`<button class="primary" disabled=${disabled || !links} onClick=${() => toggle(name, true)}><${Icon} name="link" size=${10.4} />Link to ${bot.name}</button>`)}
          </div>`;
        })}
        ${links?.length > 0 && !team && !bot.away && html`<p class="vault-hint" role="status"><${Icon} name="info" size=${11} /><span>${!local
          ? "Choose a local runner under Settings → Run bots with to use linked secrets."
          : mode === "neverAllow" ? "Read-only mode blocks commands, including those with linked secrets."
          : mode === "fullAccess" || mode === "workspaceOnly" ? "Ready for chat and Rounds. Ask first rules still apply."
          : "Commands with linked secrets need approval unless you choose Full access."}</span></p>`}
      </section>
      ${!bot.away && ((team && names?.length > 0) || !!grants?.length || !!grantError) && html`<section class="vault feeds">
        <div class="vault-head">
          <h3><${Icon} name="plug" size=${13} />${team ? "Read-only requests" : "Previously approved requests"}</h3>
          ${team && !adding && names?.length > 0 && html`<button class="primary" disabled=${busy || editing !== null || !grants}
            onClick=${() => { setGrantError(""); setAdding(true); }}>Add destination</button>`}
        </div>
        <p class="row about">${team
          ? `Let ${bot.name} fetch one exact URL without running a command. Only HTTPS GET is allowed. Redirects are blocked.`
          : "These requests still work independently of linked secrets. Revoking a request stops any Round that depends on it."}</p>
        ${adding && html`<${GrantForm} bot=${bot} names=${names} busy=${busy} error=${grantError}
          onCancel=${() => { setAdding(false); setGrantError(""); }}
          onGrant=${({ name, url, auth }) => destinations(() => grantDestination(bot.id, name, url, auth))} />`}
        ${!adding && grantError && html`<div class="provider-error" role="alert">
          <span>${grantError}</span><button class="link" disabled=${disabled} onClick=${() => destinations()}>Reload</button>
        </div>`}
        ${grants?.map((grant) => html`<div class="row" key=${grant.id}>
          <${Destination} grant=${grant} />
          <button class="link danger" disabled=${disabled}
            onClick=${() => destinations(() => revokeDestination(bot.id, grant.id))}>Revoke</button>
        </div>`)}
      </section>`}
    </div>
    <div class="vault-info">
      <h4><${Icon} name="lock" size=${11} />Stored in ${store}</h4>
      <p>Only names appear here. Replacing or forgetting a secret removes access for all bots.</p>
      ${team ? html`<h4><${Icon} name="team" size=${11} />Shared responses</h4>
        <p>Other team members may see what a request returns. Approve only services you trust.</p>`
        : html`<h4><${Icon} name="link" size=${11} />Who can use a link?</h4>
        <p>All of the linked bot’s skills can use the secret. Unlink it anytime to stop automatic use.</p>`}
    </div>
    ${forgetting && html`<${Dialog} label=${`Forget ${forgetting}?`} role="alertdialog" onClose=${() => setForgetting(null)}>
      <div class="alert">
        <h4>Forget ${forgetting}?</h4>
        <p>All bots will lose access. To use it again, you’ll have to enter it again.</p>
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
    ${name && html`<p>Replacing this secret removes access for all bots.</p>`}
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

const headers = { bearer: "Authorization: Bearer", apiKey: "X-API-Key" };

/** Exactly what goes where. The host stands out, since that's who gets the secret. */
export function Destination({ grant }) {
  const [, scheme, host, path] = /^(https:\/\/)([^/?#\\]+)(.*)$/s.exec(grant.url) ?? [, "", "", grant.url];
  return html`<span class="destination">
    <span class="secret-header"><${Icon} name="key" size=${10.4} /><span><code>${grant.name}</code> · ${headers[grant.auth]}</span></span>
    <span dir="ltr"><b>GET</b> ${scheme}<strong>${host}</strong>${path.split(/(?<=[/?&])/).map((part) => html`${part}<wbr />`)}</span>
  </span>`;
}

function urlProblem(url) {
  if (url.length > 2048) return "Use up to 2,048 characters for the URL.";
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "https:" || !parsed.hostname.includes(".") || /^[\d.]+$/.test(parsed.hostname)
      || parsed.hostname.startsWith("[") || parsed.username || parsed.password || url.includes("#")) {
      return "Use HTTPS with a domain name and no credentials or fragment.";
    }
    if (parsed.port || parsed.href !== url) return "Use a lowercase domain, a path (or /) and no port.";
  } catch {
    return "Enter the full HTTPS URL.";
  }
}

function GrantForm({ bot, names, busy, error, onCancel, onGrant }) {
  const [name, setName] = useState(names[0]), [auth, setAuth] = useState("bearer");
  const [url, setUrl] = useState(window.demo?.name === "vault-grant" ? "https://api.github.com/repos/example/mobile/issues" : "");
  const [review, setReview] = useState(null);
  const issue = urlProblem(url);
  const submit = (event) => {
    event.preventDefault();
    if (!busy && !issue) setReview({ name, auth, url });
  };
  return html`<form class="credentials" autocomplete="off" onSubmit=${submit}>
    <label class="entry">Secret<span class="vault-choice"><select aria-label="Secret" value=${name} disabled=${busy} onChange=${(event) => setName(event.target.value)}>
      ${names.map((item) => html`<option value=${item}>${item}</option>`)}
    </select><${Icon} name="updown" size=${9.6} /></span></label>
    <label class="entry">Header<span class="vault-choice"><select aria-label="Header" value=${auth} disabled=${busy} onChange=${(event) => setAuth(event.target.value)}>
      ${Object.entries(headers).map(([key, text]) => html`<option value=${key}>${text}</option>`)}
    </select><${Icon} name="updown" size=${9.6} /></span></label>
    <label class="entry">Exact HTTPS URL
      <input value=${url} required spellcheck="false" autocapitalize="off" disabled=${busy} placeholder="https://api.example.com/releases"
        dir="ltr" onInput=${(event) => setUrl(event.target.value)} />
    </label>
    ${url && issue && html`<p role="alert">${issue}</p>`}
    <p>Use a trusted destination. It will receive the secret in the header. Never put secrets in the URL.</p>
    ${error && html`<div class="provider-error" role="alert">${error}</div>`}
    <div>
      <button type="button" class="link" disabled=${busy} onClick=${onCancel}>Cancel</button>
      <button class="primary" disabled=${busy || !!issue}>Review access</button>
    </div>
    ${review && html`<${Dialog} label="Always allow this destination?" role="alertdialog" onClose=${() => setReview(null)}>
      <div class="grant-review">
        <span class="key-tile"><${Icon} name="shield" size=${16} /></span>
        <h3>Always allow ${bot.name}?</h3>
        <${Destination} grant=${review} />
        <p>Only approve a destination you trust. It will receive this secret on every request. Redirects are blocked.</p>
        <p>${bot.name} can repeat this exact request in chat and Rounds without asking until you revoke access. The response may be shared with the team.</p>
        <div>
          <button type="button" class="push" autofocus onClick=${() => setReview(null)}>Cancel</button>
          <button type="button" class="primary" onClick=${() => { setReview(null); onGrant(review); }}>Always allow</button>
        </div>
      </div>
    </${Dialog}>`}
  </form>`;
}
