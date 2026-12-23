// What the user did that didn't work, such as when the home can't be reached. It's told where they did it.

/** Every place on the page that can tell, by the element it's for, with how to. See `Failed` in parts.js. */
const places = new Map(), watchers = new Set();

/** Has `tell` hear what fails in `element`, or an empty text when something else is tried there. Gives how to stop. */
export function tellAt(element, tell) {
  places.set(element, tell);
  return () => places.get(element) === tell && places.delete(element);
}

/** Calls back after each failure, as a switch then still shows what the user wanted. */
export function onFailed(tell) {
  watchers.add(tell);
  return () => watchers.delete(tell);
}

/** The places around what the user clicked or typed in, from the inside out. */
function around() {
  // A form is sent as a whole, by a button in it.
  const { target, submitter } = window.event ?? {}, from = submitter ?? (target instanceof Element ? target : document.activeElement);
  return [...places.keys()].filter((it) => it.contains(from)).sort((a, b) => a.contains(b) ? 1 : -1);
}

/** Tells the user why `work` fails, in its own words. Gives whether it worked. It has to be called right when they do
 * something. What closes meanwhile, such as a dialog, leaves it to what's behind it. */
export async function attempt(work) {
  const found = around();
  places.get(found[0])?.("");
  try {
    await work;
    return true;
  } catch (reason) {
    const why = typeof reason === "string" ? reason : "That didn’t work. Try again.";
    const place = found.find((it) => places.has(it));
    if (place) places.get(place)(why);
    else console.error(why);
    watchers.forEach((tell) => tell());
    return false;
  }
}
