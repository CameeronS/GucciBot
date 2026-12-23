// People with an account, their homes, and a mail service that only collects what it's given.
import { sign } from "node:crypto";
import { createServer } from "node:http";
import { newHome } from "./callers.mjs";

/** Takes mails as Resend does, and keeps them. `answers` is what it says next, 200 unless a test wants trouble. */
export async function mailbox() {
  const mails = [];
  const box = { mails, answers: 200 };
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += part;
    if (box.answers === 200) mails.push({ ...JSON.parse(body), headers: request.headers });
    response.writeHead(box.answers, { "Content-Type": "application/json" }).end('{"id":"1"}');
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  box.vars = { MAIL_URL: `http://127.0.0.1:${server.address().port}/emails`, MAIL_KEY: "test-key", MAIL_FROM: "GucciBot <hello@example.com>" };
  box.codeFor = (email) => /\d{6}/.exec(mails.findLast(({ to }) => to[0] === email).subject)[0];
  box.stop = () => new Promise((done) => server.close(done));
  return box;
}

let callers = 0;
/** Asks the account server something, as another caller each time unless a test says who. */
export async function call(url, method, path, { token, body, from = `203.0.113.${(callers += 1) % 250}`, type = "application/json" } = {}) {
  const headers = { "CF-Connecting-IP": from, ...(token && { Authorization: `Bearer ${token}` }), ...(body && { "Content-Type": type }) };
  const answer = await fetch(`${url}/v1/account${path}`, { method, headers, body: body && JSON.stringify(body) });
  const text = await answer.text();
  return { status: answer.status, text, ...JSON.parse(text) };
}

/** Another code than `code`. */
export const wrong = (code) => String((Number(code) + 1) % 1_000_000).padStart(6, "0");

export const enter = (url, request, code, name = "Test PC") => call(url, "POST", "/sign-ins", { body: { request, code, name, platform: "windows" } });

export async function signIn(url, box, email, name) {
  const { request } = await call(url, "POST", "/codes", { body: { email } });
  return enter(url, request, box.codeFor(email), name);
}

/** Adds a home, or tries to with something wrong about it. */
export async function addHome(url, token, home = newHome(), { ticket, signer = home, name = "Test Mac", host = new URL(url).host, relay = "https://relay.example" } = {}) {
  ticket ??= (await call(url, "POST", "/tickets", { token, body: {} })).ticket;
  const signature = sign(null, Buffer.from(`guccibot-account 1 add ${host}\n${ticket}`), signer.privateKey);
  const proof = Buffer.concat([home.key, signature]).toString("hex");
  return { ...home, ticket, ...(await call(url, "POST", "/homes", { body: { ticket, id: home.id, proof, name, kind: "mac", relay } })) };
}

/** The home's socket. `next()` gives what it's told, `{closed: code}`, or `{refused: true}` when it never opened. */
export function hear(url, token) {
  const ws = new WebSocket(`${url.replace("http", "ws")}/v1/account/hear`, { headers: { "CF-Connecting-IP": "203.0.113.251", Authorization: `Bearer ${token}` } });
  const [got, waiting] = [[], []];
  const take = (what) => (waiting.length ? waiting.shift()(what) : got.push(what));
  ws.onmessage = ({ data }) => take(JSON.parse(data));
  ws.onclose = ({ code }) => take({ closed: code });
  // Node tells of a refusal only like this.
  ws.onerror = () => ws.readyState !== WebSocket.OPEN && take({ refused: true });
  const next = () => (got.length ? Promise.resolve(got.shift()) : new Promise((done) => waiting.push(done)));
  return { next, say: (what) => ws.send(typeof what === "string" ? what : JSON.stringify(what)), close: () => ws.close() };
}
