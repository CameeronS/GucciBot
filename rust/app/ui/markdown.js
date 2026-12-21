import { h, html, useMemo, useState } from "./preact.js";
import { lexer } from "./marked.js";
import { copy, openLink } from "./app.js";
import { Tagged } from "./tags.js";

/** Detects common Markdown syntax so pasted docs and structured messages auto-format cleanly. */
const MARKDOWN_HINT = /(^|\n)\s*(#{1,6}\s+\S|```|>\s+\S|[-*+]\s+\S|\d+\.\s+\S|---\s*$|\|[^|\n]+\|)|\*\*[^*\n]+\*\*|`[^`\n]+`|\[[^\]\n]+\]\(https?:\/\/[^)\s]+\)/;

export function hasMarkdown(text) {
  return typeof text === "string" && MARKDOWN_HINT.test(text);
}

export function Copy({ text, label = "Copy" }) {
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
  return html`<button class="copy" onClick=${save}>${status}</button>`;
}

function link(token, bots) {
  const label = renderTokens(token.tokens, bots);
  if (!/^https?:\/\//i.test(token.href) || !URL.canParse(token.href)) return label;
  return html`<a href=${token.href} title=${token.href} onClick=${(event) => {
    event.preventDefault();
    openLink(token.href);
  }}>${label}</a>`;
}

const cells = (row, tag, bots) => h("tr", {}, row.map((cell) => h(tag, {}, renderTokens(cell.tokens, bots))));

// Only construct known elements. HTML, images and unsupported tokens remain text.
function renderTokens(tokens, bots) {
  return tokens.map((token) => {
    const { type, text, tokens } = token;
    switch (type) {
      case "space": return null;
      case "br": return h("br");
      case "hr": return h("hr");
      case "text": return tokens ? renderTokens(tokens, bots) : bots?.length ? html`<${Tagged} text=${text} bots=${bots} />` : text;
      case "paragraph": return h("p", {}, renderTokens(tokens, bots));
      case "strong": case "em": case "del": case "blockquote": return h(type, {}, renderTokens(tokens, bots));
      case "heading": return h("h" + token.depth, {}, renderTokens(tokens, bots));
      case "codespan": return h("code", {}, text);
      case "code": return html`<div class="snippet"><${Copy} text=${text} label="Copy code" /><pre><code>${text}</code></pre></div>`;
      case "link": return link(token, bots);
      case "image": return text;
      case "list": return h(token.ordered ? "ol" : "ul", token.ordered ? { start: token.start } : {},
        token.items.map((item) => h("li", {}, renderTokens(item.tokens, bots))));
      case "table": return html`<div class="table-scroll"><table>
        <thead>${cells(token.header, "th", bots)}</thead><tbody>${token.rows.map((row) => cells(row, "td", bots))}</tbody>
      </table></div>`;
      default: return token.raw;
    }
  });
}

export function Markdown({ text, bots }) {
  const body = useMemo(() => {
    try {
      return renderTokens(lexer(text), bots);
    } catch {
      return text;
    }
  }, [text, bots]);
  return html`<div class="markdown selectable">${body}</div>`;
}
