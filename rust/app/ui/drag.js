// Dragging bots in the sidebar: before or after another, into a group or out of one, or onto one to make a team.
import { html, useEffect, useRef, useState } from "./preact.js";
import { act } from "./app.js";
import { Face } from "./face.js";

/** How close to the edge of the list it starts to scroll. The strip to take a bot out covers most of that. */
const edge = 46;
/** A team takes holding still on a bot: `settle` before the row starts to fill, then `holdFor` while it fills.
 * Moving more than `still` pixels starts over. */
const settle = 200, still = 4;
export const holdFor = 600;
/** How far past its edges a row or group still counts, so the gaps between them do too. */
const slack = 4;

/** Letting go either places the bots in `group` before `before`, or teams them up `with` a bot. */
const place = (group, before, mark, into, text, hold = null) => ({ kind: "place", group, before, mark, into, text, hold });
const team = (bot) => ({ kind: "team", with: bot.id, text: `Release to team up with ${bot.name}` });

/** What the page asks Rust to do with `bots` there. */
const actOn = (drop, bots) => drop.kind === "team" ? ["teamUp", { bots, with: drop.with }] : ["place", { bots, group: drop.group, before: drop.before }];

/** The groups that `bots` are in, besides being on their own. */
export const homesOf = ({ groups }, bots) => groups.filter((group) => bots.some((bot) => bot.group === group.id));
export const takeOut = (homes) => `Take out of ${homes.length === 1 ? homes[0].name : "groups"}`;

const within = (y, { top, bottom }) => y >= top - slack && y < bottom + slack;

/** What dropping `moving` at `x`, `y` in `list` does, if anything. */
function aim(view, moving, x, y, list, strip) {
  const box = strip?.getBoundingClientRect(), homes = homesOf(view, moving);
  if (box && x >= box.left && x <= box.right && y >= box.top && y <= box.bottom) return place(null, null, { out: true }, null, takeOut(homes));
  const { left, right, top, bottom } = list.getBoundingClientRect();
  if (x < left || x > right || y < top || y > bottom) return null;
  const into = (group) => group && moving.some((bot) => bot.group !== group.id) ? group.id : null;
  const say = (group) => group ? into(group) && `Move to ${group.name}` : homes.length ? takeOut(homes) : null;
  const groupOf = (element) => view.groups.find((group) => group.id === element.closest("section")?.dataset.group);
  const row = [...list.querySelectorAll("[data-bot]")].find((row) => within(y, row.getBoundingClientRect()));
  if (row) {
    const bot = view.bots.find(({ id }) => id === row.dataset.bot), group = groupOf(row), id = group?.id ?? null;
    if (!bot || moving.some((it) => it.id === bot.id)) return null;
    const { top, height } = row.getBoundingClientRect(), at = (y - top) / height;
    const hold = !group?.isTeam && at > 0.3 && at < 0.7 ? bot.id : null;
    const text = hold ? `Hold still to team up with ${bot.name}` : say(group) || `Move ${at < 0.5 ? "before" : "after"} ${bot.name}`;
    return at < 0.5 ? place(id, bot.id, { bot: bot.id, edge: "before" }, into(group), text, hold)
      : place(id, row.nextElementSibling?.dataset.bot ?? null, { bot: bot.id, edge: "after" }, into(group), text, hold);
  }
  const section = [...list.querySelectorAll("section[data-group]")].find((section) => within(y, section.getBoundingClientRect()));
  const group = section && groupOf(section);
  if (!group) return null;
  const last = [...section.querySelectorAll("[data-bot]")].at(-1)?.dataset.bot;
  const mark = last ? { bot: last, edge: "after" } : section.querySelector("p") ? { empty: group.id } : null;
  return place(group.id, null, mark, into(group), say(group));
}

/** Lets bots in `list` be dragged. `drag` is what's going on, and `pick` goes on every row with the bots that row moves.
 * `strip` is where to drop bots to take them out of their groups. The system's own dragging never gets here, as the
 * app takes it for files. `onDrop` is told before a drop makes a new team. */
export function useDrag(view, list, strip, onDrop) {
  const [drag, setDrag] = useState(null), now = useRef(), stop = useRef();
  now.current = view;
  useEffect(() => () => stop.current?.(), []);
  useEffect(() => void (view.isUsable || stop.current?.()), [view.isUsable]);

  const pick = (event, ids) => {
    if (event.button || event.ctrlKey || !view.isUsable) return;
    stop.current?.();
    const from = event, over = new AbortController(), { signal } = over;
    let at = event, frame = null, dwell = null;
    const bots = () => ids.map((id) => now.current.bots.find((bot) => bot.id === id)).filter(Boolean);
    const holdToTeam = (drop) => {
      const id = drop?.hold ?? null, { clientX: x, clientY: y } = at;
      const hasMoved = dwell && dwell.stage !== "armed" && Math.hypot(x - dwell.x, y - dwell.y) > still;
      if (dwell?.id !== id || hasMoved) {
        clearTimeout(dwell?.timer);
        dwell = id && { id, x, y, stage: "settling" };
        const next = (stage, after, then) => (dwell.timer = setTimeout(() => ((dwell.stage = stage), show(), then?.()), after));
        if (dwell) next("arming", settle, () => next("armed", holdFor));
      }
      const bot = dwell?.stage === "armed" && now.current.bots.find((bot) => bot.id === id);
      return bot ? team(bot) : drop && { ...drop, arming: dwell?.stage === "arming" ? id : null };
    };
    const find = () => holdToTeam(aim(now.current, bots(), at.clientX, at.clientY, list.current, strip.current));
    const show = () => bots().length ? setDrag({ bots: bots(), x: at.clientX, y: at.clientY, drop: find() }) : stop.current();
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
      clearTimeout(dwell?.timer);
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
      const moving = bots().map((bot) => bot.id), drop = frame !== null && moving.length && find();
      stop.current();
      if (drop) (onDrop(drop), act(...actOn(drop, moving)));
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
  listen("click", (event) => {
    if (!event.detail) return;
    event.stopPropagation();
    event.preventDefault();
    done.abort();
  });
  for (const name of ["pointerup", "pointercancel", "pointerdown"]) listen(name, () => setTimeout(() => done.abort()));
}

/** The bots at the pointer, and what letting go there does. */
export const Dragged = ({ bots, x, y, drop }) => html`<div class=${drop?.kind === "team" ? "dragged ready" : "dragged"} style=${{ "--x": `${x}px`, "--y": `${y}px` }} aria-hidden="true">
  <span class="faces">${bots.slice(0, 3).map((bot) => html`<${Face} key=${bot.id} bot=${bot} size=${26} still />`)}</span>
  <span><strong>${bots.length > 1 ? `${bots.length} bots` : bots[0].name}</strong>${drop?.text && html`<small>${drop.text}</small>`}</span>
</div>`;
