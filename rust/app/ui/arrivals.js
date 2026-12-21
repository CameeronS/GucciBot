// Movement for lists whose rows come, go and change places: rules, rounds and secrets.
import { useLayoutEffect, useRef } from "./preact.js";

const calm = matchMedia("(prefers-reduced-motion: reduce)");
const rows = (place) => [...place.children, ...place.querySelectorAll("li")];

/** Follows a list by its `keys`, which are null while it loads. What was already in `place` slides to its new spot when
 * they change, and `isNew` says which came after the list first showed. `of` is whose list it is. */
export function useArrivals(keys, of) {
  const place = useRef(), known = useRef({}), before = useRef(null), now = keys?.join("\n");
  if (known.current.of !== of || !known.current.first) known.current = { of, now, first: keys && new Set(keys) };
  // Our caller renders before anything on the page changes, so this is still where everything was.
  else if (known.current.now !== now) {
    known.current.now = now;
    if (place.current && !calm.matches) before.current = rows(place.current).map((row) => [row, row.offsetTop]);
  }
  useLayoutEffect(() => {
    for (const [row, top] of before.current ?? []) {
      const by = row.isConnected && top - row.offsetTop;
      if (by) row.animate({ translate: [`0 ${by}px`, "0 0"] }, { duration: 240, easing: "cubic-bezier(.2, .8, .2, 1)" });
    }
    before.current = null;
  }, [now]);
  return { place, isNew: (key) => !!known.current.first && !known.current.first.has(key) };
}
