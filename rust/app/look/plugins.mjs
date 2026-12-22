// Stands in for what Rust does with the plugins: signing in, failing at it, linking computers. The page tests run it in the
// page, and the verify skill in its server.

const accounts = { gmail: "you@example.com", outlook: "you@outlook.com" };
const by = { gmail: "Google", outlook: "Microsoft" };
const off = { account: { is: "off" }, email: null, watches: [], withheld: [] };
const soon = () => Math.floor(Date.now() / 1000) + 300;

/** A view with nothing connected, everything connected (`connected`) or each plugin with something wrong (`broken`). */
export function seed(view, how = "nothing") {
  const [first, second] = view.bots;
  const mail = {
    gmail: { ...structuredClone(off), access: "write", isSetUp: false },
    outlook: { ...structuredClone(off), access: "read", isSetUp: false },
    news: [], cards: [],
  };
  const state = { view, notion: {}, elevenlabs: { enabled: false, hasKey: false, voiceId: "", problem: null }, next: null };
  Object.assign(view, { mail, isConnected: false, isConnecting: false, connectionProblem: null, environments: [], connectUrl: null });
  if (how === "nothing") return state;
  const isBroken = how === "broken";
  Object.assign(mail.gmail, { isSetUp: true, email: accounts.gmail, watches: [{ from: "anna@example.com" }, "important"], withheld: [second.id],
    account: isBroken ? { is: "broken", what: "Google ended this sign-in. Sign in again." } : { is: "connected", what: accounts.gmail } });
  Object.assign(mail.outlook, { isSetUp: true, email: accounts.outlook, watches: ["primary"],
    account: isBroken ? { is: "broken", what: "Microsoft couldn’t be reached. Check your internet connection and try again." } : { is: "connected", what: accounts.outlook } });
  Object.assign(view, { isConnected: !isBroken, connectUrl: "https://guccibot-connect.example.workers.dev",
    connectionProblem: isBroken ? "T3 Code isn’t running on this PC. Open it and try again." : null,
    environments: [
      { id: "studio", name: "Mac Studio", url: "http://192.168.1.20:3789", runners: ["claude", "codex"], online: !isBroken, lastSeen: soon() - 300, ...(!isBroken && { latencyMs: 14 }), trouble: isBroken ? "refused" : null },
      { id: "linux", name: "Linux Box", url: "http://192.168.1.21:3789", runners: ["t3Code"], online: false, lastSeen: soon() - 90000, trouble: "unreachable" },
    ] });
  second.home = "studio";
  state.notion[first.id] = { access: "whole", workspace: "Acme", problem: isBroken ? "Notion ended this sign-in. Reconnect to go on." : null };
  state.notion[second.id] = isBroken ? { access: "unknown", workspace: null, problem: "Couldn’t read this connection from secure storage." }
    : { access: "selected", workspace: "Acme", problem: null };
  state.elevenlabs = { enabled: true, hasKey: true, voiceId: "21m00Tcm4TlvDq8ikWAM", playback: { model: "eleven_flash_v2_5", format: "mp3" },
    problem: isBroken ? "ElevenLabs reached a usage limit." : null };
  return state;
}

/** What happens to `state`. `changed(what)` is told when it does by itself, and a sign-in takes `wait` milliseconds. Set
 * `state.next` to have the next one `fail`, be `refuse`d, be `decline`d by the user or `hold` until it's cancelled. */
export function standIn(state, { changed, wait = 1000 }) {
  const { view } = state, timers = {}, before = {};
  const cancelNotion = { now: null };
  const take = () => [state.next, state.next = null][0];
  /** Ends in `done(why, how)` unless it's cancelled, with nothing or what went wrong. */
  const signIn = (key, words, done) => {
    const how = take();
    clearTimeout(timers[key]);
    if (how !== "hold") timers[key] = setTimeout(() => {
      done(how && (words[how] ?? words.refuse), how);
      changed("view");
    }, wait);
  };
  const signInMail = (service, work = () => {}) => {
    const mail = view.mail[service];
    if (mail.account.is === "connecting") return;
    before[service] = mail.account;
    mail.account = { is: "connecting" };
    signIn(service, {
      fail: `The ${by[service]} sign-in took too long. Try again.`,
      refuse: service === "gmail" ? "Google refused the sign-in. Check that the Gmail API is on in your Google Cloud project."
        : "Microsoft refused the sign-in. Check the ID, and that http://localhost is a redirect address of your app.",
      decline: `You didn't let GucciBot use ${service === "gmail" ? "Gmail" : "Outlook"}.`,
    }, (why, how) => {
      // The service only asks the user when it knows the app.
      if (!why || how === "decline") mail.isSetUp = true;
      if (why && before[service].is === "connected") return Object.assign(mail, { account: before[service] }), view.problem = why;
      if (why) return mail.account = { is: "broken", what: why };
      work(mail);
      mail.email = accounts[service];
      mail.account = { is: "connected", what: mail.email };
    });
  };
  const cancelMail = (service) => {
    const mail = view.mail[service];
    clearTimeout(timers[service]);
    if (mail.account.is === "connecting") mail.account = mail.email ? before[service] : { is: "off" };
  };
  /** An address, or a domain for everyone there. */
  const senderOf = (typed) => {
    const sender = typed.trim().replace(/^@+/, "").toLowerCase();
    return /^(?=[a-z\d])([a-z\d.+_-]+@)?[a-z\d+_][a-z\d+_-]*(\.[a-z\d+_][a-z\d+_-]*)+$/.test(sender) && sender;
  };
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const later = (note) => setTimeout(() => {
    note.stage = { is: "sent" };
    changed("view");
  }, wait / 2);

  const acts = {
    connect() {
      Object.assign(view, { isConnecting: true, connectionProblem: null });
      signIn("t3", { fail: "The T3 Code sign-in ran out. Try again with a new code.", refuse: "T3 Code didn’t allow it. Pick Full access when it asks." }, (why) => {
        Object.assign(view, { isConnecting: false, isConnected: !why, connectionProblem: why ?? null });
      });
    },
    cancelConnect() {
      clearTimeout(timers.t3);
      view.isConnecting = false;
    },
    disconnectT3() {
      acts.cancelConnect();
      const how = take();
      Object.assign(view, how ? { connectionProblem: "I couldn't remove the T3 Code sign-in. Try again." } : { isConnected: false, connectionProblem: null });
    },
    retryEnvironment({ id }) {
      const how = take(), computer = view.environments.find((it) => it.id === id);
      computer.trouble = null;
      setTimeout(() => {
        Object.assign(computer, how ? { lastSeen: soon(), trouble: how === "refuse" ? "refused" : "unreachable" } : { online: true, trouble: null, latencyMs: 31 });
        changed("view");
      }, wait);
    },
    setConnectUrl: ({ url }) => view.connectUrl = String(url ?? "").trim().replace(/\/+$/, "") || null,
    unlinkEnvironment({ id }) {
      view.environments = view.environments.filter((it) => it.id !== id);
      for (const bot of view.bots) if (bot.home === id) bot.home = null;
    },
    connectOutlook({ client, access }) {
      if (!client && !view.mail.outlook.isSetUp) return view.problem = "Give the Application (client) ID of your app at Microsoft.";
      signInMail("outlook", (mail) => mail.access = access);
    },
    reconnectMail({ service }) {
      const mail = view.mail[service];
      if (mail.isSetUp) signInMail(service);
      else mail.account = { is: "broken", what: "Connect it again from the start." };
    },
    cancelMail: ({ service }) => cancelMail(service),
    disconnectMail({ service }) {
      cancelMail(service);
      // Gmail's client came with a secret, which goes too.
      Object.assign(view.mail[service], { account: { is: "off" }, email: null }, service === "gmail" ? { isSetUp: false } : { access: "read" });
      view.mail.cards = view.mail.cards.filter((it) => it.service !== service);
      view.mail.news = view.mail.news.filter((it) => it.service !== service);
    },
    chooseMailAccess({ service, access }) {
      const mail = view.mail[service];
      if (service === "gmail" || !mail.email || access === "write" && mail.access === "write") return;
      if (access === "write") return signInMail(service, (mail) => mail.access = access);
      cancelMail(service);
      mail.access = access;
    },
    letBotUseMail({ service, bot, on }) {
      const mail = view.mail[service], others = mail.withheld.filter((it) => it !== bot);
      mail.withheld = on ? others : [...others, bot];
    },
    watchMail({ service, what }) {
      const mail = view.mail[service];
      if (what.from !== undefined) what = { from: senderOf(what.from) };
      if (what.from === false) return view.problem = "Type a whole address, or what's after the @ for everyone there.";
      if (!mail.watches.some((it) => same(it, what))) mail.watches.push(what);
    },
    unwatchMail: ({ service, what }) => view.mail[service].watches = view.mail[service].watches.filter((it) => !same(it, what)),
    dismissMail: ({ id }) => view.mail.cards = view.mail.cards.filter((it) => it.id !== id),
    dismissNewMail: () => view.mail.news = [],
  };
  for (const [name, is] of [["sendMail", "draft"], ["addEvent", "event"]]) {
    acts[name] = ({ id }) => {
      const { note } = view.mail.cards.find((it) => it.id === id) ?? {}, how = take();
      if (note?.is !== is || !["ready", "failed"].includes(note.stage.is)) return;
      note.stage = { is: "sending" };
      if (how === "refuse") return setTimeout(() => (note.stage = { is: "failed", what: "The service refused it. Nothing went out." }, changed("view")), wait / 2);
      if (how) return setTimeout(() => (note.stage = { is: "unsure" }, changed("view")), wait / 2);
      later(note);
    };
  }

  const sleep = () => new Promise((done) => setTimeout(done, wait));
  const notionOf = (bot) => ({ bot, access: "off", workspace: null, problem: null, ...state.notion[bot] });
  const commands = {
    async pick_gmail_client() {
      // The user closes the choice without a file.
      if (state.next === "close") return void take();
      signInMail("gmail");
    },
    async link_environment({ name, url, code }) {
      const how = take();
      await sleep();
      if (how === "fail") throw "I couldn’t reach that computer. Check that guccibot-node runs there.";
      if (how === "refuse") throw code ? "That code is wrong or has run out. Get a new one on the other computer." : "That computer doesn’t accept this secret.";
      const old = view.environments.find((it) => it.url === url);
      const computer = old ?? { id: `env-${view.environments.length + 1}`, url: url || "https://example.trycloudflare.com" };
      Object.assign(computer, { name: name || (code ? "Workstation" : "Linked computer"), runners: ["claude", "codex"], online: true, lastSeen: soon(), latencyMs: 18, trouble: null });
      if (!old) view.environments.push(computer);
      changed("view");
      return computer.name;
    },
    notion_connections: async () => view.bots.map((bot) => notionOf(bot.id)),
    async notion_connect({ bot, mode, token }) {
      const how = take();
      if (mode === "off") {
        delete state.notion[bot];
        return notionOf(bot);
      }
      await new Promise((done, fail) => {
        const timer = how !== "hold" && setTimeout(done, wait);
        cancelNotion.now = () => {
          clearTimeout(timer);
          fail("Cancelled.");
        };
      });
      if (how) throw mode === "whole" ? (how === "refuse" ? "Notion didn’t allow it. Choose Allow access when it asks." : "The Notion sign-in took too long. Try again.")
        : "Notion doesn’t accept this token. Copy it again from your integration.";
      if (mode === "selected" && !token) throw "Paste a Notion token first.";
      state.notion[bot] = { access: mode, workspace: "Acme", problem: null };
      return notionOf(bot);
    },
    async notion_cancel() {
      cancelNotion.now?.();
    },
    elevenlabs_settings: async () => state.elevenlabs,
    async set_elevenlabs({ enabled, apiKey, voiceId, playback }) {
      const how = take(), { hasKey, playback: before } = state.elevenlabs;
      await new Promise((done) => setTimeout(done, wait / 4));
      if (how) throw "Couldn't access the ElevenLabs key in secure storage. Check your permissions and try again.";
      state.elevenlabs = { enabled, hasKey: hasKey || !!apiKey, voiceId, problem: null, playback: playback ?? before ?? { model: "eleven_flash_v2_5", format: "mp3" } };
      changed("elevenlabs");
      return state.elevenlabs;
    },
    async forget_elevenlabs() {
      state.elevenlabs = { enabled: false, hasKey: false, voiceId: "", problem: null };
      changed("elevenlabs");
      return state.elevenlabs;
    },
  };
  return {
    /** Whether it was one of the plugins' acts. */
    act({ do: name, ...more }) {
      acts[name]?.(more);
      return name in acts;
    },
    commands,
  };
}

/** What may be written down of a call: that there was a secret, but never which. */
export function withoutSecrets(args) {
  const hidden = ["token", "secret", "apiKey", "code", "value"];
  return Object.fromEntries(Object.entries(args ?? {}).map(([name, value]) => [name, hidden.includes(name) && value ? "(given)" : value]));
}

/** Mail and calendar cards of Outlook in the chat of `bot`, the last of them an event that's ready to add. */
export const outlookCards = (bot) => [
  { id: "answer", bot, service: "outlook", note: { is: "answer", text: "You have two things on Friday. Lunch with Anna is at 12:30, and the team dinner starts at 18:00.", letters: [
    { id: "l1", from: "Anna Berg <anna@example.com>", subject: "Lunch on Friday?", at: 1797685320000 },
  ], events: [
    { id: "e1", title: "Lunch with Anna", start: "2026-12-25T12:30:00+01:00", end: "2026-12-25T13:30:00+01:00", isAllDay: false, place: "Canal Café", who: "Anna Berg" },
    { id: "e2", title: "Team dinner", start: "2026-12-25T18:00:00+01:00", end: "2026-12-25T21:00:00+01:00", isAllDay: false, place: "", who: "" },
    { id: "e3", title: "Winter break", start: "2026-12-25", end: "2026-12-31", isAllDay: true, place: "", who: "" },
  ] } },
  { id: "event", bot, service: "outlook", note: { is: "event", title: "Project review with Anna", start: "2026-12-28T10:00:00+01:00", end: "2026-12-28T11:00:00+01:00", isAllDay: false,
    place: "Meeting room 2", guests: ["anna@example.com", "sam@example.com"], notes: "Go through the launch plan and pick a date.\n\nBring the open questions from last week.", stage: { is: "ready" } } },
];
