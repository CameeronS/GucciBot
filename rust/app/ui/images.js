// The pictures in a message.
import { html, useState } from "./preact.js";
import { imageAddress } from "./app.js";
import { Icon } from "./icons.js";
import { Dialog } from "./parts.js";

/** Pictures in a row that scrolls. With `onRemove` they're small and have a button for it. */
export function Images({ images, onRemove, disabled }) {
  const [shown, setShown] = useState(null);
  const most = onRemove ? 64 : images.length === 1 ? 190 : 100;
  return html`<div class=${`images ${onRemove ? "small" : ""}`} style=${{ "--most": `${most}px` }}>
    ${images.map((image, i) => html`<span key=${`${image.id} ${i}`}>
      <button class="plain" aria-label=${`Preview ${image.name}`} disabled=${disabled} onClick=${(event) => setShown({ image, by: event.currentTarget })}>
        <${Thumbnail} image=${image} most=${most} />
      </button>
      ${onRemove && html`<button class="remove" aria-label=${`Remove ${image.name}`} disabled=${disabled} onClick=${() => onRemove(image.id)}><${Icon} name="dismiss" size=${18} /></button>`}
    </span>`)}
    ${shown && html`<${Dialog} by=${shown.by} label=${shown.image.name} onClose=${() => setShown(null)}><img class="preview" src=${imageAddress(shown.image)} alt=${shown.image.name} /></${Dialog}>`}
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
