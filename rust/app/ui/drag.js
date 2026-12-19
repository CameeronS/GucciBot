// Dragging a bot in the sidebar onto another one, into a group or out of its own.
import { html, useEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Face } from "./face.js";

/** How close to the edge of the list it starts to scroll. The strip to take a bot out covers most of that. */
const edge = 46;

/** What dropping `bot` on this part of the sidebar does, if anything. `over` is the bot, group or strip to light up. */
function dropOn({ bots, groups }, bot, place) {
  const at = (what) => place?.closest(`[data-${what}]`)?.dataset[what];
  const home = groups.find((group) => group.id === bot.group), group = groups.find(({ id }) => id === at("group"));
  const other = bots.find(({ id }) => id === at("bot") && id !== bot.id);
  if (home && place?.closest(".take-out")) return { over: "out", text: `Take out of ${home.name}`, act: ["place", { bots: [bot.id], group: null, before: null }] };
  if (other && !group?.isTeam) return { over: other.id, text: `Team up with ${other.name}`, act: ["teamUp", { bots: [bot.id], with: other.id }] };
  if (!group || group === home) return null;
  return { over: group.id, text: `${other ? "Join" : "Add to"} ${group.name}`, act: ["place", { bots: [bot.id], group: group.id, before: null }] };
}

/** Lets the bots in `list` be dragged. `drag` is what's going on, and `pick` goes on every row. The system's own dragging
 * never gets here, as the app takes it for files. `onDrop` is told before a drop makes a new team. */
export function useDrag(view, list, onDrop) {
  const [drag, setDrag] = useState(null), now = useRef(), stop = useRef();
  now.current = view;
  useEffect(() => () => stop.current?.(), []);
  useEffect(() => void (view.isUsable || stop.current?.()), [view.isUsable]);

  const pick = (event, id) => {
    if (event.button || event.ctrlKey || !view.isUsable) return;
    stop.current?.();
    const from = event, over = new AbortController(), { signal } = over;
    let at = event, frame = null;
    const bot = () => now.current.bots.find((bot) => bot.id === id);
    const find = () => dropOn(now.current, bot(), document.elementFromPoint(at.clientX, at.clientY));
    const show = () => bot() ? setDrag({ bot: bot(), x: at.clientX, y: at.clientY, drop: find() }) : stop.current();
    const scroll = () => {
      frame = requestAnimationFrame(scroll);
      const { left, right, top, bottom } = list.current.getBoundingClientRect(), before = list.current.scrollTop;
      if (at.clientX < left || at.clientX > right) return;
      const past = Math.min(0, at.clientY - top - edge) + Math.max(0, at.clientY - bottom + edge);
      list.current.scrollTop += Math.max(-8, Math.min(8, past / 5));
      if (list.current.scrollTop !== before) show();
    };
    const listen = (name, then) => addEventListener(name, then, { signal, capture: true });
    stop.current = () => {
      over.abort();
      cancelAnimationFrame(frame);
      stop.current = null;
      setDrag(null);
    };
    listen("pointermove", (event) => {
      at = event;
      if (frame === null) {
        if (Math.hypot(at.clientX - from.clientX, at.clientY - from.clientY) < 5) return;
        list.current.setPointerCapture(event.pointerId);
        swallowClick();
        scroll();
      }
      show();
    });
    listen("pointerup", (event) => {
      at = event;
      const drop = frame !== null && bot() && find();
      stop.current();
      if (drop) (onDrop(drop), act(...drop.act));
    });
    listen("keydown", (event) => {
      if (frame === null || event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      stop.current();
    });
    listen("pointercancel", () => stop.current());
    listen("blur", (event) => event.target === window && stop.current());
  };
  return { drag, pick };
}

/** Letting go after a drag can also count as a click on the row, which would switch bots. */
function swallowClick() {
  const done = new AbortController(), listen = (name, then) => addEventListener(name, then, { signal: done.signal, capture: true });
  listen("click", (event) => (event.stopPropagation(), event.preventDefault()));
  for (const name of ["pointerup", "pointercancel", "pointerdown"]) listen(name, () => setTimeout(() => done.abort()));
}

/** The bot at the pointer, and what letting go there does. */
export const Dragged = ({ bot, x, y, drop }) => html`<div class="dragged" style=${{ "--x": `${x}px`, "--y": `${y}px` }} aria-hidden="true">
  <${Face} bot=${bot} size=${26} still /><span><strong>${bot.name}</strong>${drop && html`<small>${drop.text}</small>`}</span>
</div>`;
