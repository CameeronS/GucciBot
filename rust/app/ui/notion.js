import { html, useEffect, useState } from "./preact.js";
import { decideNotion, onNotion } from "./app.js";
import { Dialog } from "./parts.js";

export function Notion({ bot }) {
  const [request, show] = useState(null);
  useEffect(() => {
    const stop = onNotion(show);
    return () => stop?.then((off) => off());
  }, []);
  return request?.bot === bot.id && html`<${Review} key=${request.id} request=${request} name=${bot.name} close=${() => show(null)} />`;
}

function Review({ request, name, close }) {
  const [busy, wait] = useState(false), [result, finish] = useState(null);
  const cancel = () => {
    if (busy) return;
    if (!result) decideNotion(request.id, false).catch(() => {});
    close();
  };
  const approve = async () => {
    wait(true);
    try {
      const text = await decideNotion(request.id, true);
      const data = JSON.parse(text);
      finish({ text: typeof data.markdown === "string" ? data.markdown : JSON.stringify(data, null, 2) });
    } catch (error) {
      finish({ error: typeof error === "string" ? error : "Couldn’t show the result. Check Notion before retrying." });
    } finally {
      wait(false);
    }
  };
  return html`<${Dialog} label="Notion" onClose=${cancel}>
    <div class="notion-review">
      <strong>Notion · ${name}</strong>
      ${result ? html`
        ${result.error || html`<p>Untrusted content from Notion. This result stays out of chat.</p><pre>${result.text}</pre>`}`
      : html`
        <p>${request.write ? "This changes Notion and may notify or invite people." : "Send this request to Notion?"}</p>
        <strong>${request.tool}</strong>
        <pre>${JSON.stringify(request.args, null, 2)}</pre>`}
      <div>
        <button class="push" disabled=${busy} onClick=${cancel}>${result || busy ? "Close" : "Cancel"}</button>
        ${!result && html`<button class="push default" disabled=${busy} onClick=${approve}>${busy ? "Sending…" : "Approve once"}</button>`}
      </div>
    </div>
  </${Dialog}>`;
}
