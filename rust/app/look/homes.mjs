// Stands in for what Rust does with homes and devices, on the JSON of docs/homes.md. The page tests run it in the page, and
// the verify skill in its server.

const minutes = (count) => new Date(Date.now() + count * 60_000).toISOString();
/** Looks like a QR code, and can't be scanned. */
const picture = () => {
  const eye = (x, y) => `M${x} ${y}h7v7h-7zm1 1v5h5v-5zm1 1h3v3h-3z`;
  let dots = "", seed = 7;
  for (let y = 0; y < 25; y++) for (let x = 0; x < 25; x++) {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    if (seed > 1.1e9 && !(x < 8 && y < 8) && !(x > 16 && y < 8) && !(x < 8 && y > 16)) dots += `M${x} ${y}h1v1h-1z`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 25 25"><path fill-rule="evenodd" d="${eye(0, 0)}${eye(18, 0)}${eye(0, 18)}${dots}"/></svg>`;
};

const pc = { id: "this-pc", name: "Cameron’s PC", platform: "windows", isOn: true, lastSeen: minutes(0) };
const phone = { id: "phone", name: "Cameron’s iPhone", platform: "ios", isOn: true, lastSeen: minutes(0) };
const tablet = { id: "tablet", name: "Old tablet", platform: "android", isOn: false, lastSeen: "2026-01-04T18:20:00Z" };
const studio = { id: "studio", name: "Cameron’s MacBook", kind: "mac", standing: { is: "connected", route: "local" }, invite: null, devices: [pc, phone] };
const server = { id: "server", name: "my-vm", kind: "linux", standing: { is: "connected", route: "relay" }, invite: null, devices: [pc] };

const inAccount = {
  is: "in", email: "cameron@example.com", asked: null,
  homes: [{ id: "studio", name: "Cameron’s MacBook", kind: "mac", isOn: true }, { id: "server", name: "my-vm", kind: "linux", isOn: false }],
  devices: [{ id: "a1", name: "Cameron’s PC", platform: "windows", isThis: true, lastSeen: minutes(0) }, { id: "a2", name: "Cameron’s iPhone", platform: "ios", isThis: false, lastSeen: "2026-01-04T18:20:00Z" }],
};

/** `alone` knows no other computer. With `devices` a phone and a tablet joined this one, and it knows two homes. In
 * `elsewhere` the bots live on the MacBook. A `phone` has no bots of its own, and hasn't joined a home yet.
 * `account` is "out" where signing in is there, and "in" for who did, with the two homes in it or none for "empty". */
export function seedHomes(how = "alone", account = null) {
  return { ...seed(how), offered: null, canScan: false, asks: [], account: account && structuredClone(account === "out" ? { is: "out" } : account === "empty" ? { ...inAccount, homes: [] } : inAccount) };
}

function seed(how) {
  const here = { id: "pc", name: "Cameron’s PC", isShared: false, problem: null, invite: null, devices: [] };
  if (how === "phone") return { current: null, list: [], here: null, joining: null };
  if (how === "alone") return { current: "this", list: [], here, joining: null };
  return structuredClone({ current: how === "elsewhere" ? "studio" : "this", list: [studio, server],
    here: how === "devices" ? { ...here, isShared: true, devices: [phone, tablet] } : here, joining: null });
}

/** What the commands do to `state.homes`. `changed()` is told of each change, also one that comes later. `moved(id)` is
 * told once the home in use is another one that answered, or `null` while it hasn't. Joining takes `wait` milliseconds, and
 * `state.next` says how the next try ends, as in plugins.mjs. */
export function standInHomes(state, { changed, moved = () => {}, wait = 1000 }) {
  const { homes } = state, timers = {}, known = [studio, server];
  let codes = 0;
  const later = (key, work, time = wait) => {
    clearTimeout(timers[key]);
    timers[key] = setTimeout(() => { work(); changed(); }, time);
  };
  const find = (id) => homes.list.find((it) => it.id === id);
  /** A home only tells of its code and devices while it's connected. */
  const stand = (home, standing) => {
    const { devices } = known.find(({ id }) => id === home.id);
    Object.assign(home, { standing }, standing.is !== "connected" ? { invite: null, devices: null } : !home.devices && { devices: structuredClone(devices) });
  };
  /** This computer, or the home it's about. */
  const at = (home) => home && home !== "this" ? find(home) : homes.here ?? find(homes.current);
  const use = (id) => {
    clearTimeout(timers.use);
    if (homes.account?.asked) homes.account.asked = null;
    homes.current = id;
    if (!find(id)) return moved(id);
    moved(null);
    const { standing } = find(id);
    stand(find(id), { is: "connecting" });
    later("use", () => {
      stand(find(id), ["offline", "refused"].includes(standing.is) ? standing : { is: "connected", route: standing.route ?? "local" });
      if (find(id).standing.is === "connected") moved(id);
    });
  };
  const commands = {
    homes: () => homes,
    invite_device({ home }) {
      if (at(home) === homes.here && !homes.here.isShared) throw "Other devices can’t join this computer yet. Turn that on first.";
      at(home).invite = { code: ["7KQ4-M2XP", "R8TW-3HNC"][codes++ % 2], qr: picture(), until: minutes(5) };
    },
    cancel_invite({ home }) { at(home).invite = null; },
    join_home({ code }) {
      const how = [state.next, state.next = null][0];
      Object.assign(homes, { joining: { is: "asking" }, offered: null });
      if (how === "hold") return;
      later("join", () => {
        if (how) return homes.joining = { is: "failed", why: how === "fail" ? "No computer answered. Check that it’s on and shows its code." : "That code is wrong or ran out. Get a new one there." };
        const joined = known.find(({ id }) => id === homes.account?.asked?.home) ?? (code.startsWith("R8TW") ? server : studio);
        if (!find(joined.id)) homes.list.push(structuredClone(joined));
        homes.joining = { is: "joined", id: joined.id };
      });
    },
    scan_code() {
      const how = [state.next, state.next = null][0];
      return how === "close" ? null : how ? "https://example.com" : "guccibot://join/7KQ4M2XP?at=192.168.1.20%3A4711";
    },
    use_home: ({ id }) => use(id),
    forget_home({ id }) {
      homes.list = homes.list.filter((it) => it.id !== id);
      if (homes.current === id) use(homes.here ? "this" : null);
    },
    rename_here({ name }) { homes.here.name = name; },
    remove_device({ id, home }) { at(home).devices = at(home).devices.filter((it) => it.id !== id); },
    share_here({ on }) {
      homes.here.isShared = on;
      if (!on) homes.here.invite = null;
    },
    // Every code from a mail is 123456 here.
    send_code({ email }) {
      if (!/^\S+@\S+\.\S+$/.test(email)) throw "That's not an email address.";
      homes.account = { is: "code", email, until: minutes(10) };
    },
    enter_code({ code }) {
      if (code !== "123456") throw "That code is wrong. Check it and try again.";
      homes.account = { ...structuredClone(inAccount), email: homes.account.email };
    },
    cancel_sign_in() { homes.account = { is: "out" }; },
    sign_out() { homes.account = { is: "out" }; },
    delete_account() { homes.account = { is: "out" }; },
    end_sign_in({ id }) { homes.account.devices = homes.account.devices.filter((it) => it.id !== id); },
    add_home({ id }) {
      const { name, kind } = homes.list.find((it) => it.id === id) ?? { name: homes.here.name, kind: "windows" };
      homes.account.homes.push({ id, name, kind, isOn: true });
    },
    drop_home({ id }) { homes.account.homes = homes.account.homes.filter((it) => it.id !== id); },
    ask_home({ id }) {
      const how = [state.next, state.next = null][0], { isOn } = homes.account.homes.find((it) => it.id === id);
      homes.account.asked = { home: id, is: "waiting", isOn };
      if (isOn && how !== "hold") later("ask", () => { if (homes.account.asked) homes.account.asked.is = how ? "declined" : "shown"; });
    },
    cancel_ask() { homes.account.asked = null; },
    turn_down({ id }) { homes.asks = homes.asks.filter((it) => it.id !== id); },
    block_ask({ id }) { homes.asks = homes.asks.filter((it) => it.id !== id); },
  };
  return {
    /** Runs a command as the app does, and tells of what it changed. */
    commands: Object.fromEntries(Object.entries(commands).map(([name, work]) => [name, (args) => {
      const result = work(args ?? {});
      if (["homes", "scan_code"].includes(name)) return result;
      changed();
      return null;
    }])),
    /** The home in use gets out of reach, or comes back. */
    stand(standing) {
      stand(find(homes.current), standing);
      changed();
    },
    /** Something outside GucciBot opens a link to join with. */
    offer(link) {
      homes.offered = link;
      changed();
    },
    /** A device in the account asks to join. Its code comes a moment later. */
    knock() {
      const ask = { id: "ask", home: homes.current, name: "Cameron’s new iPhone", platform: "ios", at: minutes(0), code: null, until: null };
      homes.asks.push(ask);
      changed();
      later("knock", () => Object.assign(ask, { code: "R8TW-3HNC", until: minutes(5) }));
    },
    /** Another device used the code that shows. */
    arrive() {
      const home = [homes.here, ...homes.list].find((it) => it?.invite);
      home.invite = null;
      home.devices.push({ id: "ipad", name: "Kitchen iPad", platform: "ios", isOn: true, lastSeen: minutes(0) });
      changed();
    },
  };
}

/** Turns `view` into what the home `id` shows, in place. `views` keeps what the others showed, and `full` in it is what a new
 * one is made from. */
export function showHome(view, id, views) {
  const from = views.at ?? "this";
  if (id === null || id === from) return;
  views[from] = structuredClone(view);
  const full = views.full ?? view;
  const other = views[id] ?? { ...structuredClone(full), bots: structuredClone(full.bots).reverse(), current: full.bots.at(-1).id,
    lines: [{ createdAt: "2026-01-01T09:00:00Z", id: 1, kind: { type: "reply" }, text: "The soup is on for tonight.", images: [], imageCount: 0 }] };
  Object.assign(view, structuredClone(other));
  views.at = id;
}

/** Makes `view` a first start: one bot nobody has talked to, and no provider. Gives what it was. */
export function firstStart(view) {
  const full = structuredClone(view), [bot] = view.bots, ready = (runner, name) => ({ runner, is: "ready", name, models: [{ id: `${runner}/default`, name: "Default", provider: name }], model: `${runner}/default` });
  Object.assign(bot, { name: "GucciBot", rules: [] });
  Object.assign(view, { bots: [bot], current: bot.id, lines: [], phase: { is: "choosing" }, isUsable: false });
  Object.assign(view.agents, { isUndecided: true, providers: [ready("claude", "Claude Code 2.1.352"), { runner: "codex", is: "missing" }] });
  return full;
}
