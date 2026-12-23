// Notion: every bot has a connection of its own, to the pages the user picked or to everything.
import { html, useEffect, useRef, useState } from "./preact.js";
import { notionCancel, notionConnect, notionConnections, usePlace } from "./app.js";
import { Face } from "./face.js";
import { Icon } from "./icons.js";
import { Shown } from "./parts.js";
import { Confirm, forgetSteps, Onboarding, onlyThere, OnlyThere, Options, Part, Trouble, useHalfway } from "./plugin-parts.js";

export const modes = { selected: "Selected pages", whole: "Whole Notion" };
const accesses = [
  { id: "selected", name: "Selected pages", about: "It only reads the pages you share with it, and their subpages." },
  { id: "whole", name: "Whole Notion", about: "It reads everything you can. You approve each change in chat before it’s made." },
];
const wholeThere = "connect a bot to your whole Notion";
const inBrowser = "Finish signing in with Notion in your browser.";

/** What Rust said last, and the changes that aren't done yet. It outlives the pages, so closing one loses nothing. */
const known = { list: null, trouble: "", changes: new Map(), failed: new Map(), came: null, turn: 0 }, watchers = new Set();
const tell = () => watchers.forEach((look) => look({}));
const words = (reason, otherwise) => (typeof reason === "string" ? reason : otherwise);

export async function loadNotion() {
  const turn = ++known.turn;
  try {
    const list = await notionConnections();
    if (turn !== known.turn) return;
    Object.assign(known, { list, trouble: "" });
  } catch (reason) {
    if (turn !== known.turn) return;
    known.trouble = words(reason, "Couldn’t look up Notion’s connections.");
  }
  tell();
}

async function change(bot, mode, token = null) {
  if (known.changes.size) throw "Another bot is still connecting. Finish that first.";
  known.changes.set(bot, mode);
  known.failed.delete(bot);
  tell();
  try {
    const now = await notionConnect(bot, mode, token);
    known.turn++;
    if (mode !== "off") {
      known.came = now;
      // The steps can be closed by now.
      [stepsOf(), stepsOf(bot)].forEach(forgetSteps);
    }
    known.list = [...(known.list ?? []).filter((it) => it.bot !== bot), now];
    return now;
  } catch (reason) {
    const why = words(reason, "Couldn’t change Notion’s access.");
    if (why !== "Cancelled.") known.failed.set(bot, why);
    throw why;
  } finally {
    known.changes.delete(bot);
    tell();
  }
}
/** What the user did in the steps is kept for each bot, and for when they still pick one. */
const stepsOf = (bot) => (bot ? `notion ${bot}` : "notion");
/** For where what went wrong shows on the bot's own row. */
const quietly = (work) => work.catch(() => {});

/** With `isOn` it asks Rust when the page opens and when there's another bot. */
export function useNotion(isOn, bots) {
  const [, look] = useState();
  useEffect(() => {
    watchers.add(look);
    return () => watchers.delete(look);
  }, []);
  const ids = bots.map((bot) => bot.id).join();
  useEffect(() => { if (isOn) loadNotion(); }, [isOn, ids]);
  return known;
}

/** How one bot stands: `off`, `connecting`, `connected`, `broken` or `loading`. */
function standing({ list, trouble, changes, failed }, bot) {
  const mode = changes.get(bot.id), it = list?.find((one) => one.bot === bot.id), why = failed.get(bot.id);
  if (mode) return { is: mode === "off" ? "leaving" : "connecting", mode };
  if (!it) return why ? { is: "broken", what: why } : trouble ? { is: "broken", what: trouble, access: "unknown" } : list ? { is: "off" } : { is: "loading" };
  const more = { access: it.access, workspace: it.workspace };
  if (it.problem || it.access === "unknown") return { is: "broken", what: it.problem ?? "Couldn’t read this connection.", ...more };
  if (why) return { is: "broken", what: why, ...more, isFine: it.access !== "off" };
  return { is: it.access === "off" ? "off" : "connected", ...more };
}

const reconnect = (bot, access) => access === "whole" ? { label: "Reconnect", run: () => quietly(change(bot.id, "whole")) }
  : access === "selected" ? { label: "Reconnect", setup: { bot: bot.id, mode: "selected" } }
  : access === "unknown" ? { label: "Try again", run: loadNotion } : { label: "Try again", setup: { bot: bot.id } };

function status({ view, notion }) {
  const all = view.bots.map((bot) => ({ bot, ...standing(notion, bot) })), at = (is) => all.filter((it) => it.is === is);
  const [waiting] = at("connecting"), [broken] = at("broken"), on = all.filter((it) => it.is === "connected" || it.isFine);
  if (waiting) return { is: "connecting", what: waiting.mode === "whole" ? inBrowser : `Checking the token for ${waiting.bot.name}…`, setup: { bot: waiting.bot.id, mode: waiting.mode } };
  if (broken) return { is: "broken", what: broken.access === "unknown" || view.bots.length < 2 ? broken.what : `${broken.bot.name}: ${broken.what}`, hasMore: true, main: reconnect(broken.bot, broken.access), ...(broken.access === "whole" && !broken.isFine && { onlyThere: wholeThere }) };
  if (!on.length) return { is: at("loading").length ? "loading" : "off" };
  const places = [...new Set(on.map((it) => it.workspace).filter(Boolean))];
  const who = on.length === view.bots.length && on.length > 1 ? "All bots" : on.map((it) => it.bot.name).join(", ");
  return { is: "connected", what: [places.join(", "), who].filter(Boolean).join(" · ") };
}

function Setup({ app, options, onClose, onManage }) {
  const { bots, current } = app.view, asksBot = !options.bot && bots.length > 1;
  const [so, keep] = useHalfway(stepsOf(options.bot), { bot: options.bot ?? current, mode: options.mode ?? "selected", at: options.mode && !asksBot ? 1 : 0 }), { at } = so, go = (at) => keep({ at });
  const [hasToken, setHasToken] = useState(false), [error, setError] = useState(""), token = useRef();
  const chosen = bots.find((it) => it.id === so.bot) ?? bots[0], bot = chosen.id, isBusy = app.notion.changes.has(bot);
  // It can also be connecting without these steps.
  const mode = app.notion.changes.get(bot) ?? (app.home ? "selected" : so.mode), isWhole = mode === "whole";
  // It can have begun before these steps were open, so what came of it is in what's known.
  const [before] = useState(app.notion.came), now = app.notion.came !== before && app.notion.came.bot === bot && app.notion.came, wasBusy = useRef(false);
  useEffect(() => {
    if (wasBusy.current && !isBusy) setError(app.notion.failed.get(bot) ?? "");
    wasBusy.current = isBusy;
  }, [isBusy]);
  const connect = async () => {
    // It goes from the field to Rust and nowhere else.
    const value = isWhole ? null : token.current.value.trim();
    setError("");
    try {
      await change(bot, mode, value);
    } catch (why) {
      if (why !== "Cancelled.") setError(why);
    }
  };
  const steps = [
    asksBot && { heading: "Which bot is it for?", body: html`<p>Each bot has a connection of its own. You can add more bots later.</p>
      <${Options} label="Bot" value=${bot} onChange=${(bot) => keep({ bot })} options=${bots.map((it) => ({ id: it.id, name: it.name, about: it.job, picture: html`<${Face} bot=${it} size=${30} still />` }))} />` },
    { heading: `How much may ${chosen.name} see?`, trouble: isWhole && error, ...(isWhole && { next: "Sign in with Notion", run: connect }),
      body: html`<${Options} label="Access" options=${accesses.map((it) => app.home && it.id === "whole" ? { ...it, about: onlyThere(app.home, "give a bot this"), isOff: true } : it)} value=${mode} onChange=${(mode) => { setError(""); keep({ mode }); }} />
        <p>${isWhole ? "This also covers calendars that are connected to Notion. " : ""}A connection isn’t a sandbox: other bots, commands and threads can still pass things on.</p>` },
    !isWhole && { heading: "Paste a Notion token", next: isBusy ? "Checking…" : "Connect", isReady: hasToken, isBusy, run: connect, trouble: error,
      open: { label: "Open Notion integrations", address: "https://www.notion.so/profile/integrations" },
      body: html`<p>Make an <b>internal integration</b> that can only read content. Under <b>Access</b>, pick the pages ${chosen.name} may read. Then copy its token.</p>`,
      then: html`<label class="entry">Integration token
          <input ref=${token} name="token" type="password" autocomplete="off" spellcheck="false" disabled=${isBusy} placeholder="ntn_…" onInput=${(event) => setHasToken(!!event.target.value.trim())} />
        </label>` },
  ].filter(Boolean);
  return html`<${Onboarding} id="notion" title=${options.bot ? `Connect Notion for ${chosen.name}` : "Connect Notion"} browser=${isWhole} steps=${steps} at=${Math.min(at, steps.length - 1)} go=${go} onClose=${onClose}
    waiting=${isWhole && isBusy && { about: "Pick your workspace and choose Allow access. Come back here after that.", onCancel: notionCancel }}
    done=${now && { heading: "Notion is connected", tries: "Find the launch plan in Notion.",
      about: html`${chosen.name} can ${now.access === "whole" ? "use everything you can see" : "read the pages you picked"}${now.workspace && html` in <strong class="selectable"><${Shown} text=${now.workspace} /></strong>`}.`,
      more: html`<button type="button" class="push large" onClick=${onManage}>Manage</button>` }} />`;
}

function Manage({ app, onSetup }) {
  const { view, notion } = app;
  return html`
    <${Part} icon="robot" title="Bots">
      ${view.bots.map((bot) => html`<${BotRow} key=${bot.id} bot=${bot} home=${app.home} now=${standing(notion, bot)} isBusy=${notion.changes.size > 0} onSetup=${onSetup} />`)}
    </${Part}>
    <${Part} icon="info" title="Good to know">
      <div class="row about">Try “Find the launch plan in Notion” in chat or by voice. Reads run right away. With Whole Notion, you approve each change in chat before the bot writes.</div>
      <div class="row about">A bot plans its request with the provider that runs it. GucciBot shows the results on this computer for Codex and Gemini. Claude Code sums them up with its tools off.</div>
      <div class="row about">A connection isn’t a sandbox. Commands, T3 threads, other agents and other bots can read or pass on data by themselves, also through shared history.</div>
    </${Part}>`;
}

function BotRow({ bot, home, now, isBusy, onSetup }) {
  const [asking, setAsking] = useState(null), { is, access, workspace } = now, isOn = is === "connected" || now.isFine, place = usePlace();
  const setup = (more) => onSetup({ bot: bot.id, ...more });
  const again = reconnect(bot, access), only = home && access === "whole" && !now.isFine;
  return html`<div class="row plugin-bot" role="group" aria-label=${bot.name}>
      <${Face} bot=${bot} size=${28} still />
      <span>${bot.name}<small class=${isOn ? "is-on" : null} aria-live="polite">${isOn ? html`<${Icon} name="check" size=${10} line=${2.4} />${modes[access]}${workspace && html` · <${Shown} text=${workspace} />`}`
        : is === "connecting" ? now.mode === "whole" ? inBrowser : "Checking the token…" : is === "leaving" ? "Disconnecting…" : is === "loading" ? "Checking…" : is === "broken" ? modes[access] ?? (access === "unknown" ? "Unknown" : "Not connected") : "Off"}</small></span>
      ${is === "connecting" && now.mode === "whole" ? html`<button class="push" onClick=${notionCancel}>Cancel</button>`
        : isOn ? html`<button class="link" disabled=${isBusy} onClick=${() => setup()}>Change…</button><button class="link danger" disabled=${isBusy} onClick=${() => setAsking("Disconnect")}>Disconnect…</button>`
        : is === "off" && html`<button class="push" disabled=${isBusy} onClick=${() => setup()}>Connect…</button>`}
    </div>
    ${is === "broken" && html`<${Trouble} text=${now.what}>
      ${access && access !== "off" && !now.isFine && html`<button class="link danger" disabled=${isBusy} onClick=${() => setAsking("Forget")}>Forget connection…</button>`}
      ${!now.isFine && html`<button class="push" disabled=${isBusy || !!only} onClick=${() => again.run ? again.run() : onSetup(again.setup)}>${again.label}</button>`}</${Trouble}>
      ${only && html`<${OnlyThere} home=${home} what=${wholeThere} />`}`}
    ${asking && html`<${Confirm} title=${asking === "Forget" ? `Forget ${bot.name}’s Notion connection?` : `Disconnect Notion for ${bot.name}?`} label=${asking}
      stops=${`${bot.name} can’t read or change anything in Notion any more. Its sign-in is removed from ${place}.`}
      stays=${asking === "Forget" ? "Look in Notion for a change that may still have gone through before you connect again." : "Your pages stay, and other bots keep their own connections. You can also remove the access in Notion."}
      onYes=${() => quietly(change(bot.id, "off"))} onClose=${() => setAsking(null)} />`}`;
}

export const notion = {
  id: "notion", name: "Notion", about: "Find and read pages, and change them once you approve.",
  isThere: () => true, status, Setup, Manage, cancel: notionCancel,
  forBot(app, bot) {
    const now = standing(app.notion, bot);
    return { value: now.is === "loading" ? "Checking…" : now.is === "broken" && !now.isFine ? "Needs a look" : modes[now.access] ?? "Not connected", isOn: now.is === "connected" || now.isFine };
  },
};
