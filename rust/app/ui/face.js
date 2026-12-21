// The same shapes and colors also draw the Dock, taskbar and T3 Code icons in bot/icon.rs.
import { html, useEffect, useLayoutEffect, useRef } from "./preact.js";
import { iconAddress, levels } from "./app.js";
import faces from "./faces.json" with { type: "json" };

const { shapes, colors } = faces;
export const faceColor = (bot) => colors[bot.color % colors.length].fill;
const shapeOf = (bot) => (bot.shape ?? bot.color) % shapes.length;

/** Gives the whole window the color of this bot. */
export const useTint = (bot) => useLayoutEffect(() => document.documentElement.style.setProperty("--bot", faceColor(bot)), [bot.color]);

/** One light for every active face and picker preview in the window. */
export const FaceLight = () => html`
  <svg width="0" height="0" aria-hidden="true">
    <defs>
      <radialGradient id="face-light" cx="30%" cy="24%" r="80%">
        <stop stop-color="white" stop-opacity=".28" />
        <stop offset=".46" stop-color="white" stop-opacity="0" />
        <stop offset=".54" stop-color="#22164d" stop-opacity="0" />
        <stop offset="1" stop-color="#22164d" stop-opacity=".21" />
      </radialGradient>
    </defs>
  </svg>`;

/** Only the face that's listening needs to follow the microphone. */
export function Face({ bot, size, mood = "awake", still = false, live = false, lit = false }) {
  const place = useRef(), shape = shapes[shapeOf(bot)];
  const moves = !still && !window.demo;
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
    ${bot.icon != null ? html`<img src=${iconAddress(bot)} alt="" />` : html`
      <svg viewBox="0 0 100 100" fill="white">
        <path d=${shape.body} fill="var(--color)" />
        ${lit && html`<path d=${shape.body} fill="url(#face-light)" />`}
        <path d=${shape.shade} fill="#22164d" opacity=".12" />
        <path class="shine" d=${shape.shine} opacity=".33" />
        <g transform=${`translate(0 ${shape.y})`}>
          <g class="expression">
            <path class="eyes" d=${faces.eyes} />
            ${mood === "speaking"
              ? html`<ellipse class="mouth" cx="50" cy="8" rx="6" ry="5" />`
              : mood !== "asleep" && html`<path d=${faces.smile} fill="none" stroke="white" stroke-width="3.8" stroke-linecap="round" />`}
          </g>
        </g>
      </svg>`}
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
const spectrum = [6, 1, 7, 2, 5, 0, 8, 3, 4, 9];
const icons = [3, 1, 4, 5, 0, 7, 2, 6];

/** Give the next bot its own silhouette and color, starting with a blue sprout. */
export function nextAppearance(bots) {
  const shape = icons.find((id) => !bots.some((bot) => shapeOf(bot) === id)) ?? icons[bots.length % icons.length];
  const color = shape === icons[0] ? 0 : colors.findIndex((_, id) => !bots.some((bot) => bot.color === id));
  return { shape, color: color < 0 ? bots.length % colors.length : color };
}

/** `size` is how large the shapes are drawn. */
export function Appearance({ bot, size = 25, onChange }) {
  const color = bot.color % colors.length, shape = shapeOf(bot);
  return html`<div class="appearance">
    <div class="swatches" role="radiogroup" aria-label="Bot color">
      ${spectrum.map((i) => html`<label key=${i} title=${colors[i].name} style=${{ "--color": colors[i].fill }}>
        <input type="radio" name="color" aria-label=${colors[i].name} checked=${color === i} onChange=${() => onChange({ color: i, shape })} />
        <span />
      </label>`)}
    </div>
    <div class="shapes" role="radiogroup" aria-label="Bot icon" style=${{ "--color": faceColor(bot) }}>
      ${icons.map((i) => html`<label key=${i} title=${shapes[i].name}>
        <input type="radio" name="shape" aria-label=${shapes[i].name} checked=${shape === i} onChange=${() => onChange({ color, shape: i })} />
        <span><${Face} bot=${{ shape: i, color }} size=${size} still lit /></span>
      </label>`)}
    </div>
  </div>`;
}
