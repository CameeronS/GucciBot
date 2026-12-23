// Accounts: an email address, the homes its user added, and the devices signed in. Signing in opens no home. All a
// device gets is the list, and a way to ask a home for a code. This passes the question on, and never sees the code.
//
// The first half answers HTTP. It makes and hashes every secret, so the objects below only ever see hashes.
import { DurableObject } from "cloudflare:workers";
import { mailer } from "./mail.mjs";
import { network } from "./network.mjs";
import { hex, isSigned } from "./proof.mjs";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

const CODE_LASTS = 10 * MINUTE;
const MOST_TRIES = 5;
/** Codes for one address that nobody entered. Together with the tries, a chance of 1 in 20,000 a day to guess one. */
const MOST_CODES = { hour: 5, day: 10 };
/** Mails that one network can cause in an hour, whoever they're for. */
const MOST_MAILS = 10;
const TICKET_LASTS = 10 * MINUTE;
const ASK_LASTS = 10 * MINUTE;
/** For one home in an hour. rust/link/src/account.rs counts them too, as a home doesn't trust us with it. */
const MOST_ASKS = 5;
const MOST_DEVICES = 50;
const MOST_HOMES = 20;
const LONGEST_NAME = 64;
const LONGEST_BODY = 4096;
/** What a home may say in a minute. */
const MOST_WORDS = 60;
const PLATFORMS = ["mac", "windows", "linux", "ios", "android"];

/** Why a home's socket was closed. rust/link/src/account.rs knows the second one too. */
const REPLACED = 4001;
const TAKEN_OFF = 4010;
const TOO_MUCH = 4008;

/** What can go wrong, by the word that rust/link/src/account.rs knows it by. */
const PROBLEMS = {
  noSignIn: 503, notAnEmail: 400, notMailed: 502, tooMany: 429, tooManyCodes: 429, tooManyAsks: 429, wrongCode: 403, codeOver: 410,
  signedOut: 401, noSuchHome: 404, notValid: 400, tooManyHomes: 409, notHere: 404,
};
const no = (problem) => ({ problem });

/** Everything below `/v1/account`. */
export async function answerAccount(request, env, url) {
  const from = network(request.headers.get("CF-Connecting-IP") ?? "");
  if (!(await env.CALLS.limit({ key: from })).success) return respond(no("tooMany"));
  const path = url.pathname.slice("/v1/account".length);
  if (path === "/hear") return hear(request, env);
  for (const [method, shape, work] of ROUTES) {
    const found = method === request.method && shape.exec(path);
    if (!found) continue;
    const body = method === "POST" ? await read(request) : {};
    return respond(body ? await work({ request, env, url, from, body, id: found[1] }) : no("notValid"));
  }
  return respond(no("notHere"));
}

const respond = (result) => Response.json(result ?? {}, { status: PROBLEMS[result?.problem] ?? 200, headers: { "Cache-Control": "no-store" } });

const ROUTES = [
  ["GET", /^$/, ({ env, url }) => ({ signIn: !!mailer(env, url.hostname) })],
  ["POST", /^\/codes$/, sendCode],
  ["POST", /^\/sign-ins$/, signIn],
  ["GET", /^\/me$/, (call) => as(call, "look")],
  ["DELETE", /^\/me$/, (call) => as(call, "remove")],
  ["DELETE", /^\/devices\/([0-9a-f]{16})$/, (call) => as(call, "signOut", call.id)],
  ["POST", /^\/tickets$/, ticket],
  ["POST", /^\/homes$/, addHome],
  ["DELETE", /^\/homes\/([0-9a-f]{64})$/, (call) => as(call, "dropHome", call.id)],
  ["POST", /^\/asks$/, (call) => as(call, "ask", call.body.home, random(8))],
  ["GET", /^\/asks\/([0-9a-f]{16})$/, (call) => as(call, "lookAtAsk", call.id)],
  ["DELETE", /^\/asks\/([0-9a-f]{16})$/, (call) => as(call, "withdraw", call.id)],
];

async function sendCode({ env, url, from, body }) {
  const send = mailer(env, url.hostname);
  if (!send) return no("noSignIn");
  const email = emailOf(body.email);
  if (!email) return no("notAnEmail");
  if (!(await env.SENDERS.get(env.SENDERS.idFromName(from)).count())) return no("tooManyCodes");
  // Cloudflare may remember an object's name for longer than the account lasts.
  const id = env.ACCOUNTS.idFromName(await hash(email));
  const request = secret(id);
  const code = String(crypto.getRandomValues(new Uint32Array(1))[0] % 1_000_000).padStart(6, "0");
  // The same for an address with an account and one without.
  const problem = await env.ACCOUNTS.get(id).expect(email, await hash(request), await hash(`${request} ${code}`));
  if (problem) return problem;
  const text = `${code} is your code to sign in to GucciBot. Enter it on the device you're signing in on. It works once, for 10 minutes.\n\n`
    + "If you didn't ask for it, you can ignore this mail. Don't give the code to anyone.\n";
  return (await send({ to: email, subject: `${code} is your GucciBot code`, text })) ? { request } : no("notMailed");
}

async function signIn({ env, body: { request, code, name, platform } }) {
  const account = find(env, request);
  if (!account || !/^\d{6}$/.test(code)) return no(account ? "wrongCode" : "codeOver");
  const token = secret(account.id);
  const device = { id: random(8), token: await hash(token), name: tidy(name), platform: platformOf(platform) };
  const result = await account.enter(await hash(request), await hash(`${request} ${code}`), device);
  return result.problem ? result : { ...result, token };
}

async function ticket(call) {
  const account = find(call.env, bearer(call.request));
  if (!account) return no("signedOut");
  const made = secret(account.id);
  return (await as(call, "expectHome", await hash(made))) ?? { ticket: made };
}

/** The ticket says whose account it is, and the signature that it's really that home. */
async function addHome({ env, url, body: { ticket, id, proof, ...about } }) {
  const account = find(env, ticket);
  if (!account) return no("signedOut");
  const said = new TextEncoder().encode(`guccibot-account 1 add ${url.host}\n${ticket}`);
  const isIt = /^[0-9a-f]{64}$/.test(id) && /^[0-9a-f]{192}$/.test(proof) && (await isSigned(id, said, Uint8Array.from(proof.match(/../g), (byte) => parseInt(byte, 16))));
  const card = cardOf(about);
  if (!isIt || !card) return no("notValid");
  const token = secret(account.id);
  return (await account.addHome(await hash(ticket), { id, token: await hash(token), ...card })) ?? { token };
}

/** Does `work` for whoever holds the token. */
async function as({ env, request }, work, ...what) {
  const token = bearer(request);
  const account = find(env, token);
  return account ? account[work](await hash(token), ...what) : no("signedOut");
}

/** A home's socket, on which it hears who asks. */
async function hear(request, env) {
  if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return new Response("This needs a WebSocket.\n", { status: 426 });
  const token = bearer(request);
  const account = find(env, token);
  if (!account) return respond(no("signedOut"));
  return account.fetch("https://account/hear", { headers: { Upgrade: "websocket", "X-Token-Hash": await hash(token) } });
}

/** Starts with the account it's for, as the Worker has no other way to know. The rest nobody can guess. */
const secret = (id) => `${id}.${random(32)}`;
const random = (length) => hex(crypto.getRandomValues(new Uint8Array(length)));
const hash = async (text) => hex(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
const bearer = (request) => /^Bearer (\S+)$/.exec(request.headers.get("Authorization") ?? "")?.[1];

/** The account of a secret. Cloudflare only takes ids that it made here, so a stranger can't make up objects. */
function find(env, secret) {
  const [, id] = /^([0-9a-f]{64})\.[0-9a-f]{64}$/.exec(secret) ?? [];
  try {
    return id ? env.ACCOUNTS.get(env.ACCOUNTS.idFromString(id)) : null;
  } catch {
    return null;
  }
}

/** JSON only, which a web page elsewhere can't send without asking first. */
async function read(request) {
  const length = Number(request.headers.get("Content-Length") ?? Infinity);
  if (length > LONGEST_BODY || !/^application\/json\b/i.test(request.headers.get("Content-Type") ?? "")) return null;
  const body = await request.json().catch(() => null);
  return body && typeof body === "object" ? body : null;
}

function emailOf(text) {
  if (typeof text !== "string") return null;
  const email = text.trim().normalize("NFC").toLowerCase();
  return email.length <= 254 && /^[^\s\p{C}@,;:<>()"\\[\]]+@[^\s\p{C}@,;:<>()"\\[\]]+\.[^\s\p{C}@.,;:<>()"\\[\]]+$/u.test(email) ? email : null;
}

const tidy = (name) => [...String(name ?? "").replace(/\p{Cc}/gu, "")].slice(0, LONGEST_NAME).join("").trim() || "No name";
const platformOf = (platform) => (PLATFORMS.includes(platform) ? platform : "other");

/** What a home says of itself, or nothing when its relay isn't an address. */
function cardOf({ name, kind, relay }) {
  if (relay != null && !(typeof relay === "string" && relay.length <= 200 && /^https?:\/\//.test(relay) && URL.canParse(relay))) return null;
  return { name: tidy(name), kind: platformOf(kind), relay: relay ?? null };
}

/** How often one network had mail sent, so that nobody can fill mailboxes from here. It's forgotten after an hour. */
export class Sender extends DurableObject {
  count() {
    const { kv } = this.ctx.storage;
    const sent = (kv.get("sent") ?? []).filter((at) => at > Date.now() - HOUR);
    if (sent.length >= MOST_MAILS) return false;
    kv.put("sent", [...sent, Date.now()]);
    this.ctx.storage.setAlarm(Date.now() + HOUR);
    return true;
  }

  alarm() {
    return this.ctx.storage.deleteAll();
  }
}

/**
 * One address and all that belongs to it, as a single value, so deleting it leaves nothing. Every change is
 * made in one go without waiting for anything, so two calls can't get in each other's way: a code is good once.
 *
 *     {email, isMade, codes: [{request, code, at, tries}], tickets: [{ticket, at}],
 *      devices: [{id, token, name, platform, lastSeen}], homes: [{id, token, name, kind, relay}],
 *      asks: [{id, home, device, name, platform, at, is}]}
 *
 * `request`, `code`, `ticket` and `token` are hashes. That of a code has the request in it, which only the device knows,
 * so the million codes can't be tried on it. An ask `is` "waiting", "shown", "declined" or "over".
 */
export class Account extends DurableObject {
  words = { minute: 0, count: 0 };

  constructor(ctx, env) {
    super(ctx, env);
    // Answered without waking the object.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  read() {
    const it = this.ctx.storage.kv.get("account") ?? { codes: [], tickets: [], devices: [], homes: [], asks: [] };
    const now = Date.now();
    it.codes = it.codes.filter(({ at }) => now - at < DAY);
    it.tickets = it.tickets.filter(({ at }) => now - at < TICKET_LASTS);
    it.asks = it.asks.filter(({ at }) => now - at < HOUR);
    for (const ask of it.asks) if (now - ask.at >= this.lasts("ASK_SECONDS", ASK_LASTS)) ask.is = "over";
    return it;
  }

  save(it) {
    this.ctx.storage.kv.put("account", it);
    if (it.codes.length || it.tickets.length || it.asks.length) this.ctx.storage.setAlarm(Date.now() + DAY);
  }

  /** Tests can't wait that long. */
  lasts(name, usual) {
    return this.env[name] ? this.env[name] * 1000 : usual;
  }

  /** Forgets what's too old, and an address that nobody signed in with. */
  alarm() {
    const it = this.read();
    if (it.isMade || it.codes.length) this.save(it);
    else return this.ctx.storage.deleteAll();
  }

  /** A code is on its way to the address. */
  expect(email, request, code) {
    const it = this.read();
    const now = Date.now();
    if (it.codes.length >= MOST_CODES.day || it.codes.filter(({ at }) => now - at < HOUR).length >= MOST_CODES.hour) return no("tooManyCodes");
    it.email = email;
    it.codes.push({ request, code, at: now, tries: 0 });
    this.save(it);
    return null;
  }

  enter(request, code, device) {
    const it = this.read();
    const sent = it.codes.find((sent) => sent.request === request);
    if (!sent || sent.tries >= MOST_TRIES || Date.now() - sent.at >= this.lasts("CODE_SECONDS", CODE_LASTS)) return no("codeOver");
    if (sent.code !== code) {
      sent.tries += 1;
      this.save(it);
      return no(sent.tries >= MOST_TRIES ? "codeOver" : "wrongCode");
    }
    it.codes = it.codes.filter((other) => other !== sent);
    it.isMade = true;
    it.devices.push({ ...device, lastSeen: Date.now() });
    if (it.devices.length > MOST_DEVICES) it.devices.sort((a, b) => b.lastSeen - a.lastSeen).length = MOST_DEVICES;
    this.save(it);
    return { device: device.id, email: it.email };
  }

  look(token) {
    const it = this.read();
    const device = it.devices.find((device) => device.token === token);
    if (!device) return no("signedOut");
    if (Date.now() - device.lastSeen > HOUR) {
      device.lastSeen = Date.now();
      this.save(it);
    }
    return {
      email: it.email,
      device: device.id,
      homes: it.homes.map(({ token, ...home }) => ({ ...home, isOn: this.ears(home.id).length > 0 })),
      devices: it.devices.map(({ token, lastSeen, ...device }) => ({ ...device, lastSeen: new Date(lastSeen).toISOString() })),
    };
  }

  /** Itself or another one. What it asked is over too. */
  signOut(token, id) {
    const it = this.read();
    if (!it.devices.some((device) => device.token === token)) return no("signedOut");
    it.devices = it.devices.filter((device) => device.id !== id);
    for (const ask of it.asks) if (ask.device === id) ask.is = "over";
    this.save(it);
    for (const home of it.homes) this.tell(it, home.id);
    return null;
  }

  async remove(token) {
    if (!this.read().devices.some((device) => device.token === token)) return no("signedOut");
    for (const ws of this.ctx.getWebSockets()) hangUp(ws, TAKEN_OFF, "The account is gone.");
    await this.ctx.storage.deleteAll();
    return null;
  }

  expectHome(token, ticket) {
    const it = this.read();
    if (!it.devices.some((device) => device.token === token)) return no("signedOut");
    it.tickets.push({ ticket, at: Date.now() });
    this.save(it);
    return null;
  }

  /** A home that's added again gets a new token, and the one before ends. */
  addHome(ticket, home) {
    const it = this.read();
    if (!it.tickets.some((known) => known.ticket === ticket)) return no("signedOut");
    it.tickets = it.tickets.filter((known) => known.ticket !== ticket);
    it.homes = it.homes.filter(({ id }) => id !== home.id);
    if (it.homes.length >= MOST_HOMES) return no("tooManyHomes");
    it.homes.push(home);
    this.save(it);
    for (const ws of this.ears(home.id)) hangUp(ws, TAKEN_OFF, "The home was added again.");
    return null;
  }

  /** By a device, or by the home itself. */
  dropHome(token, id) {
    const it = this.read();
    if (!it.devices.some((device) => device.token === token) && !it.homes.some((home) => home.token === token && home.id === id)) return no("signedOut");
    it.homes = it.homes.filter((home) => home.id !== id);
    it.asks = it.asks.filter((ask) => ask.home !== id);
    this.save(it);
    for (const ws of this.ears(id)) hangUp(ws, TAKEN_OFF, "The home was taken off the account.");
    return null;
  }

  /** Asking again while the last one is open changes nothing. */
  ask(token, home, id) {
    const it = this.read();
    const device = it.devices.find((device) => device.token === token);
    if (!device) return no("signedOut");
    if (!it.homes.some((known) => known.id === home)) return no("noSuchHome");
    const asks = it.asks.filter((ask) => ask.home === home);
    const isOn = this.ears(home).length > 0;
    const open = asks.find((ask) => ask.device === device.id && isOpen(ask));
    if (open) return { id: open.id, isOn };
    if (asks.length >= MOST_ASKS) return no("tooManyAsks");
    it.asks.push({ id, home, device: device.id, name: device.name, platform: device.platform, at: Date.now(), is: "waiting" });
    this.save(it);
    this.tell(it, home);
    return { id, isOn };
  }

  lookAtAsk(token, id) {
    const it = this.read();
    const device = it.devices.find((device) => device.token === token);
    if (!device) return no("signedOut");
    const ask = it.asks.find((ask) => ask.id === id && ask.device === device.id);
    return { is: ask?.is ?? "over", isOn: !!ask && this.ears(ask.home).length > 0 };
  }

  withdraw(token, id) {
    const it = this.read();
    const device = it.devices.find((device) => device.token === token);
    if (!device) return no("signedOut");
    const ask = it.asks.find((ask) => ask.id === id && ask.device === device.id);
    if (!ask || !isOpen(ask)) return null;
    // It still counts for the hour.
    ask.is = "over";
    this.save(it);
    this.tell(it, ask.home);
    return null;
  }

  /** The home's sockets. Usually one. */
  ears(home) {
    return this.ctx.getWebSockets(home).filter((ws) => ws.deserializeAttachment() !== "gone");
  }

  /** What a home hears is always all that's open, so it can't miss any of it. */
  tell(it, home) {
    const asks = it.asks.filter((ask) => ask.home === home && isOpen(ask)).map(({ home, is, at, ...ask }) => ({ ...ask, at: new Date(at).toISOString() }));
    for (const ws of this.ears(home)) say(ws, { asks });
  }

  fetch(request) {
    const it = this.read();
    const token = request.headers.get("X-Token-Hash");
    const home = it.homes.find((home) => home.token === token);
    if (!home) return respond(no("signedOut"));
    for (const ws of this.ears(home.id)) hangUp(ws, REPLACED, "The home connected again.");
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server, [home.id]);
    server.serializeAttachment(home.id);
    this.tell(it, home.id);
    return new Response(null, { status: 101, webSocket: client });
  }

  /** `{"card": {name, kind, relay}}` when it's another one than before, and `{"answer": {id, is}}`. */
  webSocketMessage(ws, message) {
    const id = ws.deserializeAttachment();
    if (id === "gone") return;
    if (typeof message !== "string" || message.length > LONGEST_BODY || !this.countWord()) return hangUp(ws, TOO_MUCH, "That's too much.");
    const { card, answer } = parse(message);
    const it = this.read();
    if (card) {
      const home = it.homes.find((home) => home.id === id);
      const now = cardOf(card);
      if (!home || !now || Object.keys(now).every((key) => home[key] === now[key])) return;
      Object.assign(home, now);
    } else if (answer) {
      const ask = it.asks.find((ask) => ask.id === answer.id && ask.home === id);
      if (!ask || !isOpen(ask) || ask.is === answer.is || !["shown", "declined", "over"].includes(answer.is)) return;
      ask.is = answer.is;
      this.tell(it, id);
    } else return;
    this.save(it);
  }

  webSocketClose(ws) {
    hangUp(ws, 1000, "");
  }

  webSocketError(ws) {
    hangUp(ws, 1011, "");
  }

  countWord() {
    const minute = Math.floor(Date.now() / MINUTE);
    if (this.words.minute !== minute) this.words = { minute, count: 0 };
    this.words.count += 1;
    return this.words.count <= MOST_WORDS;
  }
}

const isOpen = ({ is }) => is === "waiting" || is === "shown";

function parse(message) {
  try {
    return JSON.parse(message) ?? {};
  } catch {
    return {};
  }
}

function say(ws, what) {
  try {
    ws.send(JSON.stringify(what));
  } catch {
    // It closed a moment ago.
  }
}

/** Forgets the socket at once, rather than when the other side answers. */
function hangUp(ws, code, reason) {
  ws.serializeAttachment("gone");
  try {
    ws.close(code, reason);
  } catch {
    // It's closed already.
  }
}
