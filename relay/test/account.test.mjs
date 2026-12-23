import { after, before, describe, it } from "node:test";
import assert from "node:assert/strict";
import { newHome } from "./callers.mjs";
import { addHome, call, enter, hear, mailbox, signIn, wrong } from "./people.mjs";
import { serve } from "./serve.mjs";

const says = ({ status, problem }) => [status, problem];

describe("an account", { concurrency: true }, () => {
  let url, stop, box;
  before(async () => {
    box = await mailbox();
    ({ url, stop } = await serve(box.vars));
  });
  after(() => Promise.all([stop(), box.stop()]));

  it("is signed in to with a code from a mail, which is good once", async () => {
    assert.equal((await call(url, "GET", "")).signIn, true);
    const { request, status } = await call(url, "POST", "/codes", { body: { email: "  Ada@Example.com " } });
    assert.equal(status, 200);
    const mail = box.mails.find(({ to }) => to[0] === "ada@example.com");
    assert.deepEqual([mail.from, mail.headers.authorization, mail.headers["user-agent"]], ["GucciBot <hello@example.com>", "Bearer test-key", "guccibot-relay"]);
    const code = box.codeFor("ada@example.com");
    assert.ok(mail.text.startsWith(code));
    const { token, device, email } = await enter(url, request, code);
    assert.equal(email, "ada@example.com");
    assert.deepEqual(says(await enter(url, request, code)), [410, "codeOver"]);
    const me = await call(url, "GET", "/me", { token });
    assert.deepEqual([me.email, me.device, me.homes], ["ada@example.com", device, []]);
    assert.deepEqual(me.devices.map(({ id, name, platform }) => [id, name, platform]), [[device, "Test PC", "windows"]]);
  });

  it("takes a code once, also when it's entered twice at the same moment", async () => {
    const { request } = await call(url, "POST", "/codes", { body: { email: "twice@example.com" } });
    const code = box.codeFor("twice@example.com");
    const answers = await Promise.all(Array.from({ length: 5 }, () => enter(url, request, code)));
    assert.deepEqual(answers.map(({ status }) => status).sort(), [200, 410, 410, 410, 410]);
  });

  it("takes 5 tries for a code, and only from the device that asked for it", async () => {
    const { request } = await call(url, "POST", "/codes", { body: { email: "tries@example.com" } });
    const code = box.codeFor("tries@example.com");
    // Someone else asks for a code to the same address, and uses up their own.
    const stranger = await call(url, "POST", "/codes", { body: { email: "tries@example.com" } });
    const theirs = box.codeFor("tries@example.com");
    if (code !== theirs) assert.deepEqual(says(await enter(url, stranger.request, code)), [403, "wrongCode"]);
    for (let tries = 0; tries < 5; tries += 1) await enter(url, stranger.request, wrong(theirs));
    assert.deepEqual(says(await enter(url, stranger.request, theirs)), [410, "codeOver"]);
    const answers = [];
    for (let tries = 0; tries < 4; tries += 1) answers.push(says(await enter(url, request, wrong(code))));
    assert.deepEqual(answers, Array(4).fill([403, "wrongCode"]));
    assert.equal((await enter(url, request, code)).status, 200);
  });

  it("answers the same whether an address has an account or not", async () => {
    await signIn(url, box, "known@example.com");
    const shape = ({ status, text }) => [status, text.replace(/[0-9a-f]{64}/g, "…")];
    const [known, unknown] = [[], []];
    for (const [email, answers] of [["known@example.com", known], ["unknown@example.com", unknown]]) {
      for (let times = 0; times < 6; times += 1) {
        const asked = await call(url, "POST", "/codes", { body: { email } });
        answers.push(shape(asked));
        if (asked.request) answers.push(shape(await enter(url, asked.request, wrong(box.codeFor(email)))));
      }
    }
    assert.deepEqual(known, unknown);
    assert.deepEqual(known.at(-1), [429, '{"problem":"tooManyCodes"}'], "one address gets 5 mails an hour");
  });

  it("sends 10 mails an hour for one caller", async () => {
    const answers = [];
    for (let sent = 0; sent < 11; sent += 1) answers.push((await call(url, "POST", "/codes", { from: "192.0.2.9", body: { email: `many${sent}@example.com` } })).status);
    assert.deepEqual(answers, [...Array(10).fill(200), 429]);
  });

  it("takes only an address, and only JSON", async () => {
    for (const email of ["", "ada", "ada@example", "a b@example.com", "a@example.com,b@example.com", "a@example.com\nBcc: b@example.com", `${"a".repeat(250)}@example.com`, 7, null]) {
      assert.deepEqual(says(await call(url, "POST", "/codes", { body: { email } })), [400, "notAnEmail"], String(email));
    }
    const body = { email: "form@example.com" };
    assert.equal((await call(url, "POST", "/codes", { body, type: "text/plain" })).status, 400);
    assert.equal((await call(url, "POST", "/codes", { body: { ...body, more: "x".repeat(5000) } })).status, 400);
    assert.equal(box.mails.some(({ to }) => to[0] === "form@example.com"), false);
    assert.equal((await call(url, "GET", "/other")).status, 404);
  });

  it("ends a sign-in from another device, and itself", async () => {
    const [one, two] = [await signIn(url, box, "two@example.com", "One"), await signIn(url, box, "two@example.com", "Two")];
    const { devices } = await call(url, "GET", "/me", { token: one.token });
    assert.deepEqual(devices.map(({ name }) => name), ["One", "Two"]);
    assert.equal((await call(url, "DELETE", `/devices/${two.device}`, { token: one.token })).status, 200);
    assert.deepEqual(says(await call(url, "GET", "/me", { token: two.token })), [401, "signedOut"]);
    await call(url, "DELETE", `/devices/${one.device}`, { token: one.token });
    assert.deepEqual(says(await call(url, "GET", "/me", { token: one.token })), [401, "signedOut"]);
  });

  it("isn't opened by made-up tokens", async () => {
    const { token } = await signIn(url, box, "real@example.com");
    const [id] = token.split(".");
    for (const made of [undefined, "x", `${id}.${"0".repeat(64)}`, `${"0".repeat(64)}.${"0".repeat(64)}`]) {
      assert.deepEqual(says(await call(url, "GET", "/me", { token: made })), [401, "signedOut"]);
    }
  });

  it("lists a home that proves who it is", async () => {
    const { token } = await signIn(url, box, "homes@example.com");
    const home = await addHome(url, token);
    const { homes } = await call(url, "GET", "/me", { token });
    assert.deepEqual(homes, [{ id: home.id, name: "Test Mac", kind: "mac", relay: "https://relay.example", isOn: false }]);
    assert.equal((await addHome(url, token, home, { ticket: home.ticket })).status, 401, "a ticket is good once");
    assert.equal((await addHome(url, token, newHome(), { signer: newHome() })).status, 400);
    assert.equal((await addHome(url, token, newHome(), { host: "other.example" })).status, 400, "signed for another server");
    assert.equal((await addHome(url, token, newHome(), { relay: "file:///etc" })).status, 400);
    // The home's own token is good for the home alone.
    assert.equal((await call(url, "GET", "/me", { token: home.token })).status, 401);
    assert.equal((await call(url, "DELETE", "/me", { token: home.token })).status, 401);
    assert.equal((await call(url, "DELETE", `/homes/${home.id}`, { token: home.token })).status, 200);
    assert.deepEqual((await call(url, "GET", "/me", { token })).homes, []);
  });

  it("passes on who asks a home, and what became of it", async () => {
    const { token, device } = await signIn(url, box, "asks@example.com");
    const home = await addHome(url, token);
    const early = await call(url, "POST", "/asks", { token, body: { home: home.id } });
    assert.equal(early.isOn, false);
    const line = hear(url, home.token);
    const { asks } = await line.next();
    assert.deepEqual(asks.map(({ id, device, name, platform }) => ({ id, device, name, platform })), [{ id: early.id, device, name: "Test PC", platform: "windows" }]);
    assert.equal((await call(url, "POST", "/asks", { token, body: { home: home.id } })).id, early.id, "asking twice is asking once");
    const state = () => call(url, "GET", `/asks/${early.id}`, { token });
    assert.deepEqual([(await state()).is, (await state()).isOn], ["waiting", true]);
    line.say({ answer: { id: early.id, is: "shown" } });
    await line.next();
    assert.equal((await state()).is, "shown");
    line.say({ answer: { id: early.id, is: "declined" } });
    assert.deepEqual((await line.next()).asks, []);
    assert.equal((await state()).is, "declined");
    line.say({ card: { name: "New name", kind: "mac", relay: null } });
    const again = await call(url, "POST", "/asks", { token, body: { home: home.id } });
    assert.equal((await line.next()).asks.length, 1);
    assert.equal((await call(url, "GET", "/me", { token })).homes[0].name, "New name");
    await call(url, "DELETE", `/asks/${again.id}`, { token });
    assert.deepEqual((await line.next()).asks, []);
    for (let more = 0; more < 3; more += 1) await call(url, "DELETE", `/asks/${(await call(url, "POST", "/asks", { token, body: { home: home.id } })).id}`, { token });
    assert.deepEqual(says(await call(url, "POST", "/asks", { token, body: { home: home.id } })), [429, "tooManyAsks"], "5 in an hour");
    line.close();
  });

  it("doesn't let another account ask, look or take a home off", async () => {
    const [owner, other] = [await signIn(url, box, "owner@example.com"), await signIn(url, box, "other@example.com")];
    const home = await addHome(url, owner.token);
    const line = hear(url, home.token);
    await line.next();
    assert.deepEqual(says(await call(url, "POST", "/asks", { token: other.token, body: { home: home.id } })), [404, "noSuchHome"]);
    await call(url, "DELETE", `/homes/${home.id}`, { token: other.token });
    const { id } = await call(url, "POST", "/asks", { token: owner.token, body: { home: home.id } });
    assert.deepEqual((await line.next()).asks.map((ask) => ask.id), [id], "the first it hears of is its own");
    assert.equal((await call(url, "GET", `/asks/${id}`, { token: other.token })).is, "over");
    line.close();
  });

  it("tells a home that it was taken off, and that someone took its place", async () => {
    const { token } = await signIn(url, box, "off@example.com");
    const home = await addHome(url, token);
    const first = hear(url, home.token);
    await first.next();
    const second = hear(url, home.token);
    await second.next();
    assert.deepEqual(await first.next(), { closed: 4001 });
    await call(url, "DELETE", `/homes/${home.id}`, { token });
    assert.deepEqual(await second.next(), { closed: 4010 });
    assert.deepEqual(await hear(url, home.token).next(), { refused: true }, "its token is over");
  });

  it("closes a home's socket that says too much", async () => {
    const { token } = await signIn(url, box, "loud@example.com");
    const home = await addHome(url, token);
    const line = hear(url, home.token);
    await line.next();
    line.say("x".repeat(5000));
    assert.deepEqual(await line.next(), { closed: 4008 });
  });
});

it("a code is over after its time, and so is a question", async () => {
  const box = await mailbox();
  const { url, stop } = await serve({ ...box.vars, CODE_SECONDS: 1, ASK_SECONDS: 1 });
  const { token } = await signIn(url, box, "late@example.com");
  const home = await addHome(url, token);
  const { request } = await call(url, "POST", "/codes", { body: { email: "late@example.com" } });
  const { id } = await call(url, "POST", "/asks", { token, body: { home: home.id } });
  await new Promise((done) => setTimeout(done, 1100));
  assert.deepEqual(says(await enter(url, request, box.codeFor("late@example.com"))), [410, "codeOver"]);
  assert.equal((await call(url, "GET", `/asks/${id}`, { token })).is, "over");
  await Promise.all([stop(), box.stop()]);
});

it("says when a mail can't be sent", async () => {
  const box = await mailbox();
  const { url, stop } = await serve(box.vars);
  box.answers = 500;
  assert.deepEqual(says(await call(url, "POST", "/codes", { body: { email: "ada@example.com" } })), [502, "notMailed"]);
  await Promise.all([stop(), box.stop()]);
});

it("isn't there without a way to send mail", async () => {
  const { url, stop } = await serve();
  assert.equal((await call(url, "GET", "")).signIn, false);
  assert.deepEqual(says(await call(url, "POST", "/codes", { body: { email: "ada@example.com" } })), [503, "noSignIn"]);
  await stop();
});
