// The one place that talks to Rust. Without it, as in `look.sh`, the pages draw `window.demo` instead.
import { attempt, onFailed } from "./failures.js";
import { html, render, useEffect, useLayoutEffect, useRef, useState } from "./preact.js";

const tauri = window.__TAURI__;

/** The home whose bots the page shows, as its view says. */
let shownAt = null;
/** Asks the app for something, by the name of a command. It says whose bots the user saw when they did it, as they can be with
 * others by the time it gets there, and the app does nothing with those. */
const ask = (command, more) => (tauri ? tauri.core.invoke(command, { at: shownAt, ...more }) : console.log(command, more));

/** Sends something the user did, such as `act("switchTo", { id })`. See `Act` in view.rs. When it fails, it tells the user
 * where they did it. Gives whether it worked, so what they typed can stay until it did. */
export const act = (what, more) => attempt(tryAct(what, more));
/** The same for what tells the user itself: it fails with the reason. */
export const tryAct = async (what, more = {}) => tauri ? ask("act", { act: { do: what, ...more } }) : console.log(what, more);

/** Opens `chat` or `settings`. */
export const openWindow = (what) => ask("open_window", { what });
/** Opens a menu on the call bar: the `people` to talk to, or what's possible with the `bar`. */
export const openBarMenu = (what) => ask("open_bar_menu", { what });
/** Hides the call bar until the next time the user leaves GucciBot. */
export const closeBar = () => ask("close_bar");
/** Keeps the window wide enough for the list of bots. */
export const showSidebar = (isShown) => ask("show_sidebar", { isShown });
/** The skills with this `runner` by name, or else with what runs the chats. */
export const roundSkills = async (runner) => tauri ? ask("round_skills", { runner }) : window.demo?.skills ?? [];
export const skillConnections = async (bot) => tauri ? ask("skill_connections", { bot })
  : window.demo?.connections ?? { private: [], owned: [], enabled: [] };
export const botNotes = async (bot) => tauri ? ask("bot_notes", { bot }) : window.demo?.notes ?? [];
export const importSkill = (bot) => ask("import_skill", { bot });
export const setSkill = async (bot, name, on) => {
  if (tauri) return ask("set_skill", { bot, name, on });
  const list = window.demo.connections;
  list.enabled = on ? [...list.enabled, name] : list.enabled.filter((it) => it !== name);
  window.demo.skills = [...list.owned, ...list.private].filter((skill) => list.enabled.includes(skill.name));
};
export const usage = async () => tauri ? ask("usage") : window.demo?.usage ?? [];
export const pickImages = () => attempt(ask("pick_images"));
export const pickIcon = (bot) => attempt(ask("pick_icon", { bot }));
export const pickBotFolder = (bot) => attempt(ask("pick_bot_folder", { bot }));
/** Asks for the file Google gave the user for their own client, and signs in to Gmail with it. Done once there's a file
 * or the user closed the choice. */
export const pickGmailClient = () => ask("pick_gmail_client");
/** Adds a pasted image to the draft. `file` is what the clipboard event gives. */
export const pasteImage = (file) => {
  const at = shownAt;
  return attempt(file.arrayBuffer().then((data) => ask("paste_image", { at, name: file.name, data: [...new Uint8Array(data)] })));
};
export const openMicrophoneSettings = () => ask("open_microphone_settings");
/** The choice between Voice Isolation and the others, on a Mac. */
export const showMicrophoneModes = () => ask("show_microphone_modes");
/** Opens the folder with what the app wrote down about its errors. */
export const showLogs = () => ask("show_logs");
export const openLink = (address) => ask("open_link", { address });
export const copy = (text) => ask("copy", { text });
/** Minimizes, zooms or closes this window, for where the system's own buttons aren't shown. */
export const thisWindow = tauri?.window.getCurrentWindow();

/** The address of a message's image, or of a bot's icon. */
const address = (path) => (tauri ? tauri.core.convertFileSrc(path, "guccibot") : `guccibot://localhost/${encodeURIComponent(path)}`);
export const imageAddress = (image) => address(`image/${image.id}`);
export const iconAddress = (bot) => `${address(`icon/${bot.id}`)}?${bot.icon}`;

/** The last sounds from the microphone, apart from the view so only what shows them redraws. */
export const levels = { last: window.demo?.levels ?? Array(18).fill(0), watchers: new Set() };
const hear = (level) => {
  levels.last = level === null ? Array(18).fill(0) : [...levels.last.slice(1), level];
  levels.watchers.forEach((tell) => tell(levels.last));
};

/** Calls back with whether files are being dragged over the window. */
export const onDropping = (tell) => tauri?.event.listen("dropping", (event) => tell(event.payload));
/** Calls back when they're dropped. Rust keeps them until `attachDropped` or `readDropped` takes them. */
export const onDropped = (tell) => tauri?.event.listen("dropped", () => tell());
export const attachDropped = () => attempt(ask("attach_dropped"));
export const readDropped = () => ask("read_dropped");
/** Makes the bot in a bundle and opens its chat, or fails with what's wrong with the bundle. */
export const importBundle = async (json) => ask("import_bundle", { json });

/** Routes native menu and call bar requests to the main window. */
export const onMenu = (then) => tauri?.event.listen("menu", ({ payload }) => then(payload));

/** The version of the running app, for Settings. */
export function useVersion() {
  const [version, setVersion] = useState(window.demo?.version);
  useEffect(() => {
    tauri?.app.getVersion().then(setVersion).catch(console.error);
  }, []);
  return version;
}

/** Key material only travels from the password field to Rust. Status is safe to show in either window. */
export function useElevenLabs() {
  const [status, setStatus] = useState(null);
  useEffect(() => {
    if (!tauri) {
      setStatus({ enabled: false, hasKey: false, voiceId: "", ...window.demo?.elevenlabs });
      return;
    }
    let changed = false;
    const stop = tauri.event.listen("elevenlabs", ({ payload }) => {
      changed = true;
      setStatus(payload);
    });
    stop.then(() => ask("elevenlabs_settings")).then((saved) => {
      if (!changed) setStatus(saved);
    }).catch(() => setStatus({ problem: "Couldn’t load ElevenLabs settings." }));
    return () => stop.then((it) => it());
  }, []);
  return status;
}

export function saveElevenLabs(settings) {
  if (!tauri) return Promise.reject("ElevenLabs is unavailable in demos.");
  return settings ? ask("set_elevenlabs", settings) : ask("forget_elevenlabs");
}

/** The Vault never gives a value back, and a value only goes from a password field straight to Rust. */
export const vaultNames = async () => tauri ? ask("vault_names") : window.demo?.vault ?? [];
export const saveSecret = (name, value) => tauri ? ask("save_secret", { name, value }) : Promise.reject("There’s no Vault in demos.");
export const forgetSecret = (name) => tauri ? ask("forget_secret", { name }) : Promise.reject("There’s no Vault in demos.");
export const vaultLinks = async (bot) => tauri ? ask("vault_links", { bot }) : window.demo.links?.[bot] ?? [];
export const setVaultLink = async (bot, name, linked) => {
  if (tauri) return ask("set_vault_link", { bot, name, linked });
  const links = (window.demo.links ??= {});
  const others = (links[bot] ?? []).filter((item) => item !== name);
  return links[bot] = linked ? [...others, name] : others;
};
export const vaultGrants = async (bot) => {
  if (tauri) return ask("vault_grants", { bot });
  if (bot !== window.demo.view.current) return [];
  return window.demo.grants ??= ["round-vault", "round-list"].includes(window.demo.name)
    ? [{ id: "news", name: "GITHUB_TOKEN", url: "https://api.github.com/repos/example/mobile/releases/latest", auth: "bearer" }] : [];
};
export const grantDestination = async (bot, name, url, auth) => {
  if (tauri) return ask("grant_destination", { bot, name, url, auth });
  return window.demo.grants = [...await vaultGrants(bot), { id: crypto.randomUUID(), name, url, auth }];
};
export const revokeDestination = async (bot, id) => {
  if (tauri) return ask("revoke_destination", { bot, id });
  return window.demo.grants = (await vaultGrants(bot)).filter((grant) => grant.id !== id);
};
/** Save securely with the value, or Cancel with null, on the card with this id. */
export const answerSecret = (id, value) => tauri ? ask("answer_secret", { id, value }) : Promise.reject("There’s no Vault in demos.");
/** Send with what the user picked, `{ options, other }`, or Cancel with null, on the question with this id. */
export const answerQuestion = (id, picked) => tauri ? ask("answer_question", { id, picked }) : Promise.reject("Questions can’t be answered in demos.");
/** What each bot may do in Notion, and where. */
export const notionConnections = async () => tauri ? ask("notion_connections") : window.demo?.notion ?? [];
export const notionConnect = (bot, mode, token) => tauri ? ask("notion_connect", { bot, mode, token })
  : Promise.reject("Open the desktop app to connect Notion.");
/** Gives up on the page in the browser. */
export const notionCancel = () => attempt(ask("notion_cancel"));

/** Where the updater is. Development builds never look for updates, so theirs stays at `development`. */
export function useUpdate() {
  const [update, setUpdate] = useState(window.demo?.update);
  useEffect(() => {
    if (!tauri) return;
    let changed = false;
    const stop = tauri.event.listen("update", ({ payload }) => {
      changed = true;
      setUpdate(payload);
    });
    stop.then(() => ask("update_state")).then((saved) => {
      if (!changed) setUpdate(saved);
    });
    return () => stop.then((it) => it());
  }, []);
  return update;
}
export const checkUpdate = () => ask("check_update");
export const installUpdate = () => ask("install_update");

/** The homes and devices, as in docs/homes.md. Nothing without them, as in a version that only knows this computer. */
const homes = { now: window.demo?.homes ?? null, watchers: new Set() };
const settleHomes = (now) => {
  homes.now = now;
  homes.watchers.forEach((tell) => tell(now));
};
async function followHomes() {
  if (!tauri) return;
  let changed = false;
  await tauri.event.listen("homes", ({ payload }) => {
    changed = true;
    settleHomes(payload);
  });
  const first = await ask("homes").catch(() => null);
  if (!changed) settleHomes(first);
}
export function useHomes() {
  const [now, setNow] = useState(homes.now);
  useEffect(() => {
    setNow(homes.now);
    homes.watchers.add(setNow);
    return () => homes.watchers.delete(setNow);
  }, []);
  return now;
}
/** The home in use, unless that's this computer. */
export const otherHome = (homes) => homes?.list.find(({ id }) => id === homes.current);
/** What to call the computer the bots live on. */
export const usePlace = () => otherHome(useHomes())?.name ?? "this computer";
/** For this computer, or for the `home` with this id. */
export const inviteDevice = async (home) => {
  if (!home && !homes.now.here.isShared) await ask("share_here", { on: true });
  return ask("invite_device", home && { home });
};
export const cancelInvite = async (home) => ask("cancel_invite", home && { home });
export const joinHome = async (code) => ask("join_home", { code });
/** `this` is this computer. */
export const switchHome = async (id) => ask("use_home", { id });
export const forgetHome = async (id) => ask("forget_home", { id });
/** Of the bots that live in one home, what would go to another and what wouldn't. */
export const lookAtMove = async (from, to) => ask("look_at_move", { from, to });
/** `partly` says that the user knows that some of a chat can't be read. How it goes comes with `moving`. */
export const moveBots = async (from, to, partly) => ask("move_bots", { from, to, partly });
/** Stops a move, or takes away how it ended. */
export const endMove = async () => ask("end_move");
export const renameHere = async (name) => ask("rename_here", { name });
export const removeDevice = async (id, home) => ask("remove_device", { id, ...(home && { home }) });
export const shareHere = async (on) => ask("share_here", { on });
/** The account. Its server never gets a code to join with. */
export const sendCode = async (email) => ask("send_code", { email });
export const enterCode = async (code) => ask("enter_code", { code });
export const cancelSignIn = async () => ask("cancel_sign_in");
export const signOut = async () => ask("sign_out");
export const deleteAccount = async () => ask("delete_account");
export const endSignIn = async (id) => ask("end_sign_in", { id });
/** A home hears who asks only while devices can join it. */
export const addHome = async (id) => {
  if (id === homes.now.here.id && !homes.now.here.isShared) await ask("share_here", { on: true });
  return ask("add_home", { id });
};
export const dropHome = async (id) => ask("drop_home", { id });
export const askHome = async (id) => ask("ask_home", { id });
export const cancelAsk = async () => ask("cancel_ask");
export const turnDown = async (id) => ask("turn_down", { id });
export const blockAsk = async (id) => ask("block_ask", { id });

// What goes wrong here ends up in the journal, up to a point: a page can fail at every redraw.
let reports = 0;
const report = (what) => {
  if (tauri && reports++ < 20) ask("report", { what }).catch(() => {});
};
addEventListener("error", ({ message, filename, lineno, colno, error }) => report(error?.stack ? `${message}\n${error.stack}` : `${message} (${filename}:${lineno}:${colno})`));
addEventListener("unhandledrejection", ({ reason }) => report(`${reason}${reason?.stack ? `\n${reason.stack}` : ""}`));

/** Keeps `Page` showing what Rust says. `open` is what a demo wants open. `Waiting` is there while there's no view yet,
 * because the home is another computer. */
export async function start(Page, Waiting = () => null) {
  const Root = ({ first }) => {
    const [view, setView] = useState(first), current = useHomes()?.current;
    const open = useRef(window.initialPanel ?? window.demo?.open), told = useRef(0), [, redraw] = useState();
    // Once the page has changed, so what was done to the last bots until then still says so.
    useLayoutEffect(() => { shownAt = view?.at ?? null; }, [view]);
    useEffect(() => onFailed(() => redraw({})), []);
    useEffect(() => {
      if (!tauri) return;
      const see = ({ payload }) => {
        told.current++;
        setView(payload);
      };
      const stops = [tauri.event.listen("view", see), tauri.event.listen("level", (event) => hear(event.payload))];
      return () => stops.forEach((stop) => stop.then((it) => it()));
    }, []);
    // Another home has other bots, and the chat of the last one may not stay there as if it were its own.
    useEffect(() => {
      const before = told.current;
      // What it was told meanwhile is newer.
      if (tauri) ask("view").then((view) => { if (told.current === before) setView(view); });
    }, [current]);
    if (!view) {
      open.current = null;
      return html`<${Waiting} />`;
    }
    return html`<${Page} view=${view} open=${open.current} />`;
  };
  const [first] = await Promise.all([tauri ? ask("view") : window.demo.view, followHomes()]);
  render(html`<${Root} first=${first} />`, document.body);
}
