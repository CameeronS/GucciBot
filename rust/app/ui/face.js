// The bodies come from look/faces.mjs. They and faces.json also draw the Dock, taskbar and T3 Code icons in bot/icon.rs.
import { html, useEffect, useLayoutEffect, useRef } from "./preact.js";
import { iconAddress, levels } from "./app.js";
import faces from "./faces.json" with { type: "json" };

const { shapes, colors } = faces;
const colorOf = (bot) => bot.color % colors.length;
export const faceColor = (bot) => colors[colorOf(bot)].fill;
/** Each shape is at its best in the color of its own artwork, so a bot that has only a color gets the shape for it. */
const shapeFor = colors.map(({ art }) => shapes.findIndex(({ name }) => name === art));
const shapeOf = (bot) => bot.shape == null ? shapeFor[colorOf(bot)] : bot.shape % shapes.length;
const body = (shape, color) => `faces/${shape}-${color}.webp`;

/** Gives the whole window the color of this bot. */
export const useTint = (bot) => useLayoutEffect(() => document.documentElement.style.setProperty("--bot", faceColor(bot)), [bot.color]);

/** The body is a picture and its eyes are drawn over it, so they can move. Positions are in percents of the body. */
function Figure({ bot, mood, lit }) {
  const { eyes, radius } = shapes[shapeOf(bot)], picture = body(shapeOf(bot), colorOf(bot));
  const x = (eyes[0][0] + eyes[1][0]) / 2, y = (eyes[0][1] + eyes[1][1]) / 2;
  return html`<span class="figure" style=${{ "--eyes": `${x}% ${y}%` }}>
    <img src=${picture} alt="" decoding="sync" draggable=${false} />
    ${lit && html`<span class="shine" style=${{ maskImage: `url("${picture}")` }}><span /></span>`}
    <span class="expression">
      <span class="eyes">${eyes.map(([left, top]) => html`<span class="eye" style=${{ left: `${left}%`, top: `${top}%`, width: `${radius * 2}%` }} />`)}</span>
      ${mood === "speaking" && html`<span class="mouth" style=${{ left: `${x}%`, top: `${y + radius * 1.85}%`, width: `${radius * 1.5}%` }} />`}
    </span>
  </span>`;
}

/** Only the face that's listening needs to follow the microphone. */
export function Face({ bot, size, mood = "awake", still = false, live = false, lit = false }) {
  const place = useRef();
  // Pictures of the pages without the app always look the same.
  const moves = !still && (window.__TAURI__ || !window.demo);
  useEffect(() => {
    if (!live || mood !== "listening") return;
    const element = place.current;
    const draw = () => element.style.setProperty("--level", Math.max(0, Math.min(1, levels.last.at(-1))));
    draw();
    levels.watchers.add(draw);
    return () => {
      levels.watchers.delete(draw);
      element.style.removeProperty("--level");
    };
  }, [live, mood]);

  return html`<span class=${`face ${mood} ${moves ? "animated" : ""}`} ref=${place}
      style=${{ width: size, height: size, "--color": faceColor(bot) }} aria-hidden="true">
    ${bot.icon != null ? html`<img class="figure" src=${iconAddress(bot)} alt="" />` : html`<${Figure} bot=${bot} mood=${mood} lit=${lit} />`}
  </span>`;
}

/** Large preview with a few glints that follow the bot's color. */
export const Portrait = ({ bot, size, ...more }) => html`
  <div key=${`${shapeOf(bot)}-${bot.color}`} class="portrait" style=${{ "--color": faceColor(bot) }} aria-hidden="true">
    ${bot.icon == null && html`<svg viewBox="0 0 180 100" fill="currentColor">
      <path d="M25 25Q26 34 35 35Q26 36 25 45Q24 36 15 35Q24 34 25 25M150 54Q151 60 157 61Q151 62 150 68Q149 62 143 61Q149 60 150 54" />
      <circle cx="37" cy="65" r="2.6" opacity=".5" /><circle cx="141" cy="27" r="3" opacity=".48" />
    </svg>`}
    <${Face} bot=${bot} size=${size} ...${more} />
  </div>`;

// Stored positions stay stable even when we arrange the swatches and icons differently.
export const spectrum = [6, 1, 7, 11, 12, 2, 5, 0, 8, 3, 4, 10, 9];
const icons = [3, 8, 1, 7, 4, 0, 2, 9, 5, 6, 10, 11];

/** Give the next bot its own silhouette, in the color of its artwork while no other bot has it. The first is a blue drop. */
export function nextAppearance(bots) {
  const hasShape = (id) => bots.some((bot) => shapeOf(bot) === id), hasColor = (id) => bots.some((bot) => colorOf(bot) === id);
  const free = icons.filter((id) => !hasShape(id));
  const shape = free.find((id) => !hasColor(shapeFor.indexOf(id))) ?? free[0] ?? icons[bots.length % icons.length];
  const color = [shapeFor.indexOf(shape), ...spectrum].find((id) => !hasColor(id));
  return { shape, color: color ?? bots.length % colors.length };
}

/** Every color in a row, after whatever else there is to pick. */
export const Swatches = ({ label, name, color, onPick, children }) => html`
  <div class="swatches" role="radiogroup" aria-label=${label}>
    ${children}
    ${spectrum.map((i) => html`<label key=${i} title=${colors[i].name} style=${{ "--color": colors[i].fill }}>
      <input type="radio" name=${name} aria-label=${colors[i].name} checked=${color === i} onChange=${() => onPick(i)} />
      <span />
    </label>`)}
  </div>`;

/** `size` is how large the shapes are drawn. */
export function Appearance({ bot, size = 32, onChange }) {
  const color = colorOf(bot), shape = shapeOf(bot);
  // So the bot changes at once when they pick another color.
  useEffect(() => colors.forEach((_, i) => { new Image().src = body(shape, i); }), [shape]);
  return html`<div class="appearance">
    <${Swatches} label="Bot color" name="color" color=${color} onPick=${(color) => onChange({ color, shape })} />
    <div class="shapes" role="radiogroup" aria-label="Bot icon" style=${{ "--color": faceColor(bot), "--face": `${size}px` }}>
      ${icons.map((i) => html`<label key=${i} title=${shapes[i].name}>
        <input type="radio" name="shape" aria-label=${shapes[i].name} checked=${shape === i} onChange=${() => onChange({ color, shape: i })} />
        <span><${Face} bot=${{ shape: i, color }} size=${size} still lit /></span>
      </label>`)}
    </div>
  </div>`;
}
