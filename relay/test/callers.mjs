// Homes, devices and strangers, played with plain sockets.
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { request } from "node:http";

/** A home's Ed25519 key, and its id. */
export function newHome() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const key = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  return { key, privateKey, id: createHash("sha256").update(key).digest("hex") };
}

/** Another caller every time, unless a test says who. Cloudflare sets this header itself; run locally, it's ours. */
let callers = 0;
const caller = (address = `198.51.100.${(callers += 1) % 250}`) => ({ "CF-Connecting-IP": address });

/**
 * A socket whose messages can be waited for one by one. A closed one gives `{closed: code}`. Node says so once TCP is
 * closed too, for which the local relay takes 10 seconds, so tests run at the same time.
 */
export function dial(url, path, address) {
  const ws = new WebSocket(url.replace("http", "ws") + path, { headers: caller(address) });
  ws.binaryType = "arraybuffer";
  const [got, waiting] = [[], []];
  const take = (what) => (waiting.length ? waiting.shift()(what) : got.push(what));
  ws.onmessage = ({ data }) => take(typeof data === "string" ? data : Buffer.from(data));
  ws.onclose = ({ code }) => take({ closed: code });
  const next = () => (got.length ? Promise.resolve(got.shift()) : new Promise((done) => waiting.push(done)));
  return { ws, next, send: (data) => ws.send(data), close: () => ws.close() };
}

/** What the relay answers instead of opening a socket. */
export function refusal(url, path, address) {
  return new Promise((done, fail) => {
    const headers = { ...caller(address), Connection: "Upgrade", Upgrade: "websocket", "Sec-WebSocket-Version": 13 };
    headers["Sec-WebSocket-Key"] = randomBytes(16).toString("base64");
    const asked = request(url + path, { headers }, (response) => done(response.resume().statusCode));
    asked.on("upgrade", (_, socket) => (socket.destroy(), done(101))).on("error", fail).end();
  });
}

export function proof(home, url, challenge) {
  const said = Buffer.concat([Buffer.from(`guccibot-relay 1 home ${new URL(url).host}\n`), challenge]);
  return Buffer.concat([home.key, sign(null, said, home.privateKey)]);
}

export async function open(url, home) {
  const line = dial(url, `/v1/home/${home.id}`);
  const answer = proof(home, url, await line.next());
  line.send(answer);
  assert.equal(await line.next(), '{"ready":true}');
  return { ...line, answer };
}

export const numbered = (number, text) => {
  const head = Buffer.alloc(4);
  head.writeUInt32BE(number);
  return Buffer.concat([head, Buffer.from(text)]);
};
