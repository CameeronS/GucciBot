// A question with a few options to pick from and a box for the user's own words. Only the user answers it.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";
import { PromptLabel, Shown } from "./parts.js";

const problem = (reason) => (typeof reason === "string" ? reason : "Couldn’t send the answer.");

/** Whether a number key may pick an option: nothing is being written where it would otherwise go. The box for their own
 * words is never free, so it can start with a number. */
function isFree(event) {
  const { target } = event;
  if (!(target instanceof HTMLElement)) return true;
  if (target.matches(".writing textarea")) return !target.value && !target.readOnly;
  return !target.isContentEditable && !target.matches("textarea, select, input:not([type=radio], [type=checkbox])");
}

/** `question` is `{ text, options, several }`. `onAnswer` gets `{ options, other }` and `onCancel` nothing, and both
 * return a promise. Number keys pick, or toggle when several may be picked. The buttons stay off for a moment, so a
 * click or key meant for something else can't answer it. */
export function QuestionCard({ heading, question, onAnswer, onCancel }) {
  const form = useRef(), [picked, setPicked] = useState([]), [other, setOther] = useState("");
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const [isReady, setReady] = useState(!!window.demo);
  const { text, options, several } = question;
  useLayoutEffect(() => {
    const wait = setTimeout(() => setReady(true), 600);
    return () => clearTimeout(wait);
  }, []);
  const hasAnswer = picked.length > 0 || other.trim() !== "";
  const settle = async (work) => {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (reason) {
      setError(problem(reason));
      setBusy(false);
    }
  };
  const send = (chosen = picked, words = other) => {
    if (!isReady || busy) return;
    const answer = { options: [...chosen].sort((a, b) => a - b), other: words.trim() || null };
    if (answer.options.length || answer.other) settle(() => onAnswer(answer));
  };
  const choose = (at) => {
    if (!several) {
      setPicked([at]);
      setOther("");
    } else setPicked((now) => (now.includes(at) ? now.filter((it) => it !== at) : [...now, at]));
  };
  const write = (words) => {
    setOther(words);
    if (!several && words) setPicked([]);
  };

  const keys = useRef();
  keys.current = (event) => {
    if (event.defaultPrevented || event.repeat || event.isComposing || event.ctrlKey || event.metaKey || event.altKey) return;
    const at = "123456789".indexOf(event.key);
    if (at < 0 || at >= options.length || !isFree(event)) return;
    if (document.querySelector("dialog") || form.current?.closest("[inert]")) return;
    event.preventDefault();
    if (!isReady || busy) return;
    if (several) choose(at);
    else send([at], "");
  };
  useEffect(() => {
    const press = (event) => keys.current(event);
    addEventListener("keydown", press);
    return () => removeEventListener("keydown", press);
  }, []);

  return html`<form ref=${form} class="approval question" aria-label=${heading} autocomplete="off" onSubmit=${(event) => { event.preventDefault(); send(); }}>
    <${PromptLabel} icon="chat">Your answer needed<//>
    <div class="asking" role="alert"><span>${heading}</span></div>
    <p class="text"><${Shown} text=${text} /></p>
    <div class="options" role=${several ? "group" : "radiogroup"} aria-label=${text}>
      ${options.map((option, at) => html`<label class="option">
        <input type=${several ? "checkbox" : "radio"} name="option" checked=${picked.includes(at)} disabled=${busy} onChange=${() => choose(at)} />
        <span class="choice"><${Shown} text=${option} /></span>
        ${at < 9 && html`<kbd aria-hidden="true">${at + 1}</kbd>`}
      </label>`)}
      <input type="text" class="other" aria-label="Something else" placeholder="Something else…" spellcheck="true" disabled=${busy}
        value=${other} onInput=${(event) => write(event.target.value)} />
    </div>
    ${error && html`<small class="trouble" role="alert">${error}</small>`}
    <div class="answers">
      <small>${several ? "Pick any." : "Pick one."}</small>
      <button type="button" class="push large" disabled=${!isReady || busy} onClick=${() => settle(onCancel)}>Cancel</button>
      <button class="push large default" disabled=${!isReady || busy || !hasAnswer}>Send</button>
    </div>
  </form>`;
}
