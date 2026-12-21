// The pictures in a message.
import { html, useState } from "./preact.js";
import { imageAddress } from "./app.js";
import { Icon } from "./icons.js";
import { Dialog } from "./parts.js";

/** Pictures in a row that scrolls. A click shows one large. With `onRemove` they're small and have a button for it. */
export function Images({ images, onRemove, disabled }) {
  const [shown, setShown] = useState(null);
  const most = onRemove ? 64 : images.length === 1 ? 190 : 100;
  return html`<div class=${`images ${onRemove ? "small" : ""}`} style=${{ "--most": `${most}px` }}>
    ${images.map((image, i) => html`<span key=${`${image.id} ${i}`}>
      <button class="plain" aria-label=${`Preview ${image.name}`} disabled=${disabled} onClick=${() => setShown(image)}>
        <${Thumbnail} image=${image} most=${most} />
      </button>
      ${onRemove && html`<button class="remove" aria-label=${`Remove ${image.name}`} disabled=${disabled} onClick=${() => onRemove(image.id)}><${Icon} name="dismiss" size=${18} /></button>`}
    </span>`)}
    ${shown && html`<${Dialog} class="sheet lightbox" label=${shown.name} onClose=${() => setShown(null)}
        onPointerDown=${(event) => event.target === event.currentTarget && setShown(null)}>
      <figure>
        <img src=${imageAddress(shown)} alt=${shown.name} />
        <figcaption><span class="selectable">${shown.name}</span>
          <button class="tool" aria-label="Close preview" title="Close (Esc)" onClick=${() => setShown(null)}><${Icon} name="cross" size=${13} /></button></figcaption>
      </figure>
    </${Dialog}>`}
  </div>`;
}

/** Two pixels of the picture for each point, unless that's too large. */
function Thumbnail({ image, most }) {
  const [size, setSize] = useState({ width: most, height: most });
  const measure = ({ target: { naturalWidth: width, naturalHeight: height } }) => {
    const scale = Math.min(0.5, most * 1.4 / width, most / height);
    setSize({ width: width * scale, height: height * scale });
  };
  return html`<img src=${imageAddress(image)} alt="" style=${size} onLoad=${measure} />`;
}
