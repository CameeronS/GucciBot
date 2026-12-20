// The Vault: secrets such as API keys and passwords that bots use without seeing them. A value only goes from a
// password field here straight to the system's store, and nothing ever shows it again.
import { html, useLayoutEffect, useRef, useState } from "./preact.js";
import { answerSecret } from "./app.js";
import { isMac, Shown } from "./parts.js";

export const store = isMac ? "Keychain" : "Credential Manager";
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
