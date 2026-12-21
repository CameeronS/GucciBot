import { h, html, useLayoutEffect, useMemo, useRef, useState } from "./preact.js";
import { lexer } from "./marked.js";
import { copy, openLink } from "./app.js";
import { Tagged } from "./tags.js";
import { Icon } from "./icons.js";
import { Dialog, Glide } from "./parts.js";

// Use the same parse for layout and rendering. Leave ordinary chat (including its spacing) untouched.
function parse(text) {
  try {
    const tokens = lexer(text);
    const blocks = tokens.some(({ type }) => ["heading", "list", "code", "table", "blockquote", "hr"].includes(type));
    const inline = tokens.some((block) => block.tokens?.some(({ type }) =>
      ["em", "strong", "del", "codespan", "link", "image"].includes(type)));
    return { tokens, formatted: blocks || inline, document: blocks || (inline && tokens.length > 1) };
  } catch {
    return { tokens: null };
  }
}

/** With `bare` it's only the icon, for where there's one next to every message. */
export function Copy({ text, label = "Copy", bare = false }) {
  const [status, setStatus] = useState(label);
  async function save() {
    try {
      await copy(text);
      setStatus("Copied");
    } catch {
      setStatus("Copy failed");
    }
    setTimeout(() => setStatus(label), 1600);
  }
  const icon = { Copied: "check", "Copy failed": "warning" }[status] ?? "copy";
  return html`<button class="copy" data-done=${icon === "check" ? "" : null} aria-label=${bare ? status : null} title=${bare ? status : null} onClick=${save}>
    <${Icon} key=${icon} name=${icon} size=${11} />${bare ? null : status}
  </button>`;
}

function link(token, bots) {
  const label = renderTokens(token.tokens, bots);
  if (!/^https?:\/\//i.test(token.href) || !URL.canParse(token.href)) return label;
  return html`<a href=${token.href} title=${token.href} onClick=${(event) => {
    event.preventDefault();
    openLink(token.href);
  }}>${label}</a>`;
}

const cells = (row, tag, bots) => h("tr", {}, row.map((cell) =>
  h(tag, { style: { textAlign: cell.align || "left" }, scope: tag === "th" ? "col" : undefined }, renderTokens(cell.tokens, bots))));

// Only construct known elements. HTML, images and unsupported tokens remain text.
function renderTokens(tokens, bots) {
  return tokens.map((token) => {
    const { type, text, tokens } = token;
    switch (type) {
      case "space": return null;
      case "br": return h("br");
      case "hr": return h("hr");
      case "escape": return text;
      case "text": return tokens ? renderTokens(tokens, bots) : bots?.length && text.includes("@") ? html`<${Tagged} text=${text} bots=${bots} />` : text;
      case "paragraph": return h("p", {}, renderTokens(tokens, bots));
      case "strong": case "em": case "del": case "blockquote": return h(type, {}, renderTokens(tokens, bots));
      case "heading": return h("h" + token.depth, {}, renderTokens(tokens, bots));
      case "codespan": return h("code", {}, text);
      case "code": return html`<div class="snippet">
        <div class="code-bar"><span>${token.lang?.split(/\s+/)[0] || "Code"}</span><${Copy} text=${text} label="Copy code" /></div>
        <pre><code>${text}</code></pre>
      </div>`;
      case "link": return link(token, bots);
      case "image": return text || token.raw;
      case "checkbox": return html`<span class="task-box" role="img" aria-label=${token.checked ? "Completed" : "Incomplete"}>
        ${token.checked && html`<${Icon} name="check" size=${10} line=${2.5} />`}
      </span>`;
      case "list": return h(token.ordered ? "ol" : "ul", token.ordered ? { start: token.start } : {},
        token.items.map((item) => h("li", { class: item.task ? "task-item" : null }, renderTokens(item.tokens, bots))));
      case "table": return html`<div class="table-scroll" tabindex="0" role="region" aria-label="Table"><table>
        <thead>${cells(token.header, "th", bots)}</thead><tbody>${token.rows.map((row) => cells(row, "td", bots))}</tbody>
      </table></div>`;
      default: return token.raw;
    }
  });
}

function Markdown({ text, tokens, bots }) {
  const body = useMemo(() => tokens ? renderTokens(tokens, bots) : text, [tokens, bots, text]);
  return html`<div class="markdown selectable">${body}</div>`;
}

function Reader({ text, tokens, bots, onClose }) {
  const [source, setSource] = useState(false);
  return html`<${Dialog} class="sheet markdown-reader" label="Read message" onClose=${onClose}>
    <div class="reader-tools">
      <div role="group" aria-label="Message format">
        <button aria-pressed=${!source} onClick=${() => setSource(false)}>Preview</button>
        <button aria-pressed=${source} onClick=${() => setSource(true)}>Source</button>
        <${Glide} to='[aria-pressed="true"]' />
      </div>
      <${Copy} text=${text} label="Copy Markdown" />
      <button class="close-reader" aria-label="Close reader" title="Close (Esc)" onClick=${onClose}><${Icon} name="cross" size=${12} /></button>
    </div>
    <div class="reader-body" tabindex="0" autofocus key=${source}>
      ${source ? html`<pre class="selectable">${text}</pre>` : html`<${Markdown} text=${text} tokens=${tokens} bots=${bots} />`}
    </div>
  <//>`;
}

export function MessageBody({ text, bots, plain, sent, pause }) {
  const parsed = useMemo(() => plain ? {} : parse(text), [plain, text]);
  const body = useRef();
  const [tall, setTall] = useState(false), [open, setOpen] = useState(false), [reading, setReading] = useState(false);
  const rich = parsed.document && !sent;
  useLayoutEffect(() => {
    if (sent) return;
    const content = body.current, viewport = content.closest(".transcript");
    const measure = () => {
      // Reserve space for the sender, reading controls and transcript padding.
      const limit = rich ? Math.max(160, Math.min(380, viewport.clientHeight - 124)) : 180;
      content.parentElement.style.setProperty("--preview-height", limit + "px");
      setTall(content.offsetHeight > limit);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(content);
    if (rich) observer.observe(viewport);
    measure();
    return () => observer.disconnect();
  }, [rich, sent]);
  const content = plain ? html`<p class="selectable">${text}</p>`
    : bots && !parsed.formatted ? html`<p class="plain-message"><${Tagged} text=${text} bots=${bots} /></p>`
    : html`<${Markdown} text=${text} tokens=${parsed.tokens} bots=${bots} />`;
  if (sent) return content;
  const folded = tall && !open;
  const toggle = () => {
    pause();
    setOpen(!open);
    if (open) requestAnimationFrame(() => body.current?.closest(".message-body").scrollIntoView({ block: "nearest" }));
  };
  return html`<div class=${rich ? "message-body document" : "message-body"}>
    <div class=${folded ? "folded" : ""} onFocusIn=${() => folded && toggle()}><div ref=${body}>${content}</div></div>
    ${(tall || rich) && html`<div class="reading-actions">
      ${tall && html`<button class="more" aria-expanded=${open} onClick=${toggle}>
        <${Icon} name="down" size=${11} />${open ? "Show less" : "Show more"}
      </button>`}
      ${rich && html`<button class="read" onClick=${() => setReading(true)}><${Icon} name="expand" size=${11} />Open reader</button>`}
    </div>`}
    ${reading && html`<${Reader} text=${text} tokens=${parsed.tokens} bots=${bots} onClose=${() => setReading(false)} />`}
  </div>`;
}
