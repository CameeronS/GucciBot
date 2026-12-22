// Passes messages between a home and its devices. They're encrypted from end to end, so all it sees is who talks to
// whom, when, and how much. It stores and logs nothing: what it has to remember is attached to the open sockets, and
// they let the object sleep, so a home without devices costs nothing.
import { DurableObject } from "cloudflare:workers";
import { network } from "./network.mjs";

/** The most a Noise message can be. */
const MOST = 65535;
/** One home's devices, and those trying to be. */
const MOST_GUESTS = 64;
/** How many may dial one home in a minute, from anywhere. */
const MOST_DIALS = 120;
/** Someone who claims to be the home has this long to prove it. */
const PROOF_MS = 10_000;
const MOST_CLAIMS = 8;
/** A code is good for 5 minutes. The home ends it, and this is for when it doesn't. */
const ROOM_SECONDS = 330;
/** A code takes 5 tries. The rest is for connections that break before they try. */
const MOST_TRIES = 10;
/** What one socket may send at once, and then per second. Every message counts as a bit more than it is. */
const BURST = 32 * 1024 * 1024;
const PER_SECOND = 4 * 1024 * 1024;
const PER_MESSAGE = 4096;

/** Why a socket was closed. rust/link/src/relay.rs knows them too. */
const REPLACED = 4001;
const UNPROVEN = 4003;
const HOME_GONE = 4004;
const TOO_MUCH = 4008;
const TOO_MANY_TRIES = 4029;

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    if (pathname === "/") return new Response("This is a GucciBot relay.\n");
    const home = /^\/v1\/(?:home|device)\/([0-9a-f]{64})$/.exec(pathname);
    const room = /^\/v1\/(?:host|join)\/([A-HJ-NP-Z2-9]{3})$/.exec(pathname);
    if (!home && !room) return new Response("Not here.\n", { status: 404 });
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response("This needs a WebSocket.\n", { status: 426 });
    }
    const { success } = await (home ? env.DIALS : env.JOINS).limit({ key: network(request.headers.get("CF-Connecting-IP") ?? "") });
    if (!success) return new Response("Too many tries.\n", { status: 429 });
    const objects = home ? env.HOMES : env.ROOMS;
    return objects.get(objects.idFromName((home ?? room)[1])).fetch(request);
  },
};

/**
 * One host and its guests. The host has a single socket, on which every message starts with the number of the guest
 * it's from or for, as 4 bytes. `{"open": n}` and `{"closed": n}` tell the host of a guest, and `{"close": n}` from the
 * host sends one away.
 *
 * What a socket is, is attached to it: `{is: "claiming" | "host" | "guest" | "gone", …}`.
 */
class Hub extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    // Answered without waking the object.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
    this.budgets = new WeakMap();
  }

  accept(tag, about) {
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server, [tag]);
    server.serializeAttachment({ ...about, since: Date.now() });
    return { server, response: new Response(null, { status: 101, webSocket: client }) };
  }

  host() {
    return this.ctx.getWebSockets("host").find((ws) => ws.deserializeAttachment().is === "host");
  }

  guests() {
    return this.ctx.getWebSockets("guest").filter((ws) => ws.deserializeAttachment().is === "guest");
  }

  guest(number) {
    return this.ctx.getWebSockets(`guest ${number}`).find((ws) => ws.deserializeAttachment().is === "guest");
  }

  letIn(host) {
    const [number] = crypto.getRandomValues(new Uint32Array(1));
    if (this.guest(number)) return this.letIn(host);
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server, ["guest", `guest ${number}`]);
    server.serializeAttachment({ is: "guest", number });
    send(host, JSON.stringify({ open: number }));
    return new Response(null, { status: 101, webSocket: client });
  }

  /** Closes a socket, and forgets what it was at once rather than when the other side answers. */
  dismiss(ws, code, reason) {
    ws.serializeAttachment({ is: "gone" });
    try {
      ws.close(code, reason);
    } catch {
      // It's closed already.
    }
  }

  dismissGuests() {
    for (const guest of this.guests()) this.dismiss(guest, HOME_GONE, "The home is gone.");
  }

  async webSocketMessage(ws, message) {
    const about = ws.deserializeAttachment();
    if (about.is === "gone") return;
    if (!this.affords(ws, message, about.is === "host")) return this.leave(ws, TOO_MUCH, "That's too much at once.");
    if (about.is === "claiming") return this.prove(ws, about, message);
    if (about.is === "host") return this.fromHost(message);
    if (typeof message === "string" || message.byteLength > MOST) return this.leave(ws, TOO_MUCH, "That's too long.");
    const host = this.host();
    if (!host) return this.leave(ws, HOME_GONE, "The home is gone.");
    const numbered = new Uint8Array(4 + message.byteLength);
    new DataView(numbered.buffer).setUint32(0, about.number);
    numbered.set(new Uint8Array(message), 4);
    send(host, numbered);
  }

  fromHost(message) {
    if (typeof message === "string") {
      const guest = this.guest(closing(message));
      if (guest) this.dismiss(guest, 1000, "The home hung up.");
    } else if (message.byteLength >= 4 && message.byteLength <= MOST + 4) {
      const guest = this.guest(new DataView(message).getUint32(0));
      if (guest) send(guest, message.slice(4));
    }
  }

  webSocketClose(ws) {
    this.leave(ws, 1000, "");
  }

  webSocketError(ws) {
    this.leave(ws, 1011, "");
  }

  /** A socket goes, and whoever it was connected with learns of it. */
  leave(ws, code, reason) {
    const { is, number } = ws.deserializeAttachment();
    this.dismiss(ws, code, reason);
    if (is === "host") this.dismissGuests();
    const host = is === "guest" && this.host();
    if (host) send(host, JSON.stringify({ closed: number }));
  }

  /** The host speaks for all devices, so it may send more. Starting over after a sleep is fine: it was quiet then. */
  affords(ws, message, isHost) {
    const times = isHost ? 4 : 1;
    const now = Date.now();
    const { left, at } = this.budgets.get(ws) ?? { left: BURST * times, at: now };
    const size = typeof message === "string" ? message.length : message.byteLength;
    const rest = Math.min(BURST * times, left + ((now - at) / 1000) * PER_SECOND * times) - size - PER_MESSAGE;
    this.budgets.set(ws, { left: rest, at: now });
    return rest >= 0;
  }
}

/** One home and its devices. Its name is the SHA-256 of the home's Ed25519 key, so only the key's holder can be it. */
export class Home extends Hub {
  dials = { minute: 0, count: 0 };

  fetch(request) {
    const { host: address, pathname } = new URL(request.url);
    const [, , role, id] = pathname.split("/");
    if (role === "home") return this.claim(id, address);
    const host = this.host();
    if (!host) return new Response("That home isn't here.\n", { status: 404 });
    if (this.guests().length >= MOST_GUESTS || !this.countDial()) return new Response("Too many tries.\n", { status: 429 });
    return this.letIn(host);
  }

  countDial() {
    const minute = Math.floor(Date.now() / 60_000);
    if (this.dials.minute !== minute) this.dials = { minute, count: 0 };
    this.dials.count += 1;
    return this.dials.count <= MOST_DIALS;
  }

  claim(id, address) {
    const claims = this.ctx.getWebSockets("host").filter((ws) => ws.deserializeAttachment().is === "claiming");
    const [late, fresh] = [[], []];
    for (const ws of claims) (Date.now() - ws.deserializeAttachment().since > PROOF_MS ? late : fresh).push(ws);
    for (const ws of late) this.dismiss(ws, UNPROVEN, "That took too long.");
    if (fresh.length >= MOST_CLAIMS) return new Response("Too many tries.\n", { status: 429 });
    const challenge = crypto.getRandomValues(new Uint8Array(32));
    const { server, response } = this.accept("host", { is: "claiming", id, address, challenge });
    server.send(challenge);
    return response;
  }

  /**
   * The answer is the home's public key and its signature. That names this relay too, so another relay the home uses
   * can't pass our challenge on and take its place here.
   */
  async prove(ws, { id, address, challenge, since }, message) {
    ws.serializeAttachment({ is: "gone" });
    const proven =
      typeof message !== "string" &&
      message.byteLength === 96 &&
      Date.now() - since <= PROOF_MS &&
      (await isSigned(id, address, challenge, new Uint8Array(message)));
    if (!proven) return this.dismiss(ws, UNPROVEN, "That's not this home's key.");
    // The home restarted, or lost its network and we haven't noticed.
    const before = this.host();
    if (before) this.dismiss(before, REPLACED, "The home connected again.");
    this.dismissGuests();
    ws.serializeAttachment({ is: "host" });
    send(ws, JSON.stringify({ ready: true }));
  }
}

async function isSigned(id, address, challenge, proof) {
  const [key, signature] = [proof.slice(0, 32), proof.slice(32)];
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", key));
  if (Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("") !== id) return false;
  const said = new TextEncoder().encode(`guccibot-relay 1 home ${address}\n`);
  const signed = new Uint8Array([...said, ...challenge]);
  try {
    const verifier = await crypto.subtle.importKey("raw", key, "Ed25519", false, ["verify"]);
    return await crypto.subtle.verify("Ed25519", verifier, signature, signed);
  } catch {
    return false;
  }
}

/**
 * Where a home waits for whoever types its code. The room is named after the first 3 of the code's 8 characters, which
 * the home picked for that, so it says nothing of the other 5. Whoever takes a free room has it: all that's to gain is
 * one guess at those 5 when someone comes to join.
 */
export class Room extends Hub {
  fetch(request) {
    const [, , role] = new URL(request.url).pathname.split("/");
    let host = this.host();
    if (host && Date.now() - host.deserializeAttachment().since > (this.env.ROOM_SECONDS ?? ROOM_SECONDS) * 1000) {
      this.leave(host, HOME_GONE, "The code is too old.");
      host = undefined;
    }
    if (role === "host") {
      if (host) return new Response("That room is taken.\n", { status: 409 });
      const { server, response } = this.accept("host", { is: "host", tries: 0 });
      send(server, JSON.stringify({ ready: true }));
      return response;
    }
    if (!host) return new Response("Nobody shows that code.\n", { status: 404 });
    const about = host.deserializeAttachment();
    if (about.tries >= MOST_TRIES) {
      this.leave(host, TOO_MANY_TRIES, "That code was tried too often.");
      return new Response("Too many tries.\n", { status: 429 });
    }
    host.serializeAttachment({ ...about, tries: about.tries + 1 });
    return this.letIn(host);
  }
}

function closing(message) {
  try {
    return JSON.parse(message).close;
  } catch {
    return undefined;
  }
}

/** The other side may have gone a moment ago. Its close event follows and tidies up. */
function send(ws, message) {
  try {
    ws.send(message);
  } catch {
    // See above.
  }
}
