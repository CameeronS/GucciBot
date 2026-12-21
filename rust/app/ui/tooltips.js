// Delegate to the page so controls rendered later, including modal controls, work too.
const trigger = "[data-tooltip], button[title], label[title], .row[title], .choice[title]";
const tip = document.createElement("div");
tip.id = "control-tip";
tip.className = "control-tip";
tip.setAttribute("role", "tooltip");
tip.setAttribute("popover", "manual");

// A tip for what the control already says in full only gets in the way.
const isShown = (text) => owner.textContent.trim() === text &&
  [owner, ...owner.querySelectorAll("span, strong")].every((it) => it.scrollWidth <= it.clientWidth || getComputedStyle(it).overflowX === "visible");

let owner, target, title, timer;

function dismiss() {
  clearTimeout(timer);
  tip.remove();
  if (target?.getAttribute("aria-describedby") === tip.id) target.removeAttribute("aria-describedby");
}

function leave() {
  if (!owner) return;
  dismiss();
  changes.disconnect();
  // Don't overwrite a new title supplied by a render.
  if (title && owner.getAttribute("title") === "") owner.title = title;
  owner = target = title = null;
}

const changes = new MutationObserver(() => {
  if (!owner.isConnected || owner.title || (title && !owner.hasAttribute("title")) ||
      owner.closest("dialog:not([open])")) leave();
});

function show() {
  const text = owner.dataset.tooltip || title;
  const rect = owner.getBoundingClientRect();
  if (!text || !rect.width || !rect.height || isShown(text)) return leave();
  const shortcut = text.match(/ \((Esc|Return|Enter|(?:Ctrl\+(?:Shift\+)?|[⇧⌃⌥⌘]+).)\)$/);
  tip.textContent = shortcut ? text.slice(0, shortcut.index) : text;
  if (shortcut) {
    const key = document.createElement("kbd");
    key.textContent = shortcut[1];
    tip.append(key);
  }
  (owner.closest("dialog") || document.body).append(tip);
  tip.showPopover?.();
  if (!target.hasAttribute("aria-describedby") && text !== target.getAttribute("aria-label")) {
    target.setAttribute("aria-describedby", tip.id);
  }
  const gap = 8;
  const { width, height } = tip.getBoundingClientRect();
  const x = rect.left + (rect.width - width) / 2;
  const y = rect.top >= height + gap * 2 ? rect.top - height - gap : rect.bottom + gap;
  tip.style.left = `${Math.max(gap, Math.min(x, innerWidth - width - gap))}px`;
  tip.style.top = `${Math.max(gap, Math.min(y, innerHeight - height - gap))}px`;
}

function enter(event) {
  const keyboard = event.type === "focusin";
  if (keyboard ? !event.target.matches(":focus-visible") : event.pointerType === "touch") return;
  const next = event.target.closest(trigger);
  if (next === owner) return;
  leave();
  if (!next) return;
  owner = next;
  target = keyboard ? event.target : owner;
  // Suppress the native bubble only while the control is active.
  title = owner.title;
  if (title) owner.title = "";
  changes.observe(owner, { attributes: true, attributeFilter: ["title"] });
  changes.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["open"] });
  timer = setTimeout(show, keyboard ? 0 : 450);
}

document.addEventListener("pointerover", enter);
document.addEventListener("focusin", enter);
document.addEventListener("pointerout", (event) => {
  if (owner?.contains(event.target) && !owner.contains(event.relatedTarget)) leave();
});
document.addEventListener("focusout", (event) => {
  if (owner?.contains(event.target)) leave();
});
document.addEventListener("pointerdown", dismiss, true);
document.addEventListener("keydown", dismiss, true);
document.addEventListener("scroll", dismiss, true);
window.addEventListener("resize", dismiss);
window.addEventListener("blur", leave);
