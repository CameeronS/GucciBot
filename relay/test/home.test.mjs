import { after, before, describe, it } from "node:test";
import assert from "node:assert/strict";
import { dial, newHome, numbered, open, proof, refusal } from "./callers.mjs";
import { serve } from "./serve.mjs";

describe("a home's place", { concurrency: true }, () => {
  let url, stop;
  before(async () => ({ url, stop } = await serve()));
  after(() => stop());

  it("passes bytes both ways, and tells the home who comes and goes", async () => {
    const home = newHome();
    const line = await open(url, home);
    const [one, two] = [dial(url, `/v1/device/${home.id}`), dial(url, `/v1/device/${home.id}`)];
    const [first, second] = [JSON.parse(await line.next()).open, JSON.parse(await line.next()).open];
    assert.notEqual(first, second);
    line.send(numbered(first, "to the first"));
    line.send(numbered(second, "to the second"));
    const heard = [String(await one.next()), String(await two.next())];
    assert.deepEqual(heard.sort(), ["to the first", "to the second"]);
    one.send(Buffer.from("hello"));
    const message = await line.next();
    assert.equal(String(message.subarray(4)), "hello");
    const number = message.readUInt32BE();
    one.close();
    assert.deepEqual(JSON.parse(await line.next()), { closed: number });
    line.send(JSON.stringify({ close: number === first ? second : first }));
    assert.deepEqual(await two.next(), { closed: 1000 });
    line.close();
  });

  it("isn't given to someone else's key, a wrong signature or an old one", async () => {
    const [home, thief] = [newHome(), newHome()];
    const real = await open(url, home);
    const answers = [
      (challenge) => proof(thief, url, challenge),
      (challenge) => Buffer.concat([home.key, proof(thief, url, challenge).subarray(32)]),
      () => real.answer,
      // Signed by the home itself, but for another relay, which passed this one's challenge on.
      (challenge) => proof(home, "https://evil.example", challenge),
      () => Buffer.from("let me in"),
      () => "let me in",
    ];
    for (const answer of answers) {
      const line = dial(url, `/v1/home/${home.id}`);
      line.send(answer(await line.next()));
      assert.deepEqual(await line.next(), { closed: 4003 });
    }
    // The real one never noticed.
    const device = dial(url, `/v1/device/${home.id}`);
    assert.ok(JSON.parse(await real.next()).open);
    device.close();
    real.close();
  });

  it("goes to the home that came last, and devices start over", async () => {
    const home = newHome();
    const before = await open(url, home);
    const device = dial(url, `/v1/device/${home.id}`);
    await before.next();
    const now = await open(url, home);
    assert.deepEqual(await before.next(), { closed: 4001 });
    assert.deepEqual(await device.next(), { closed: 4004 });
    dial(url, `/v1/device/${home.id}`);
    assert.ok(JSON.parse(await now.next()).open);
    now.close();
  });

  it("says when the home isn't there", async () => {
    const home = newHome();
    assert.equal(await refusal(url, `/v1/device/${home.id}`), 404);
    const line = await open(url, home);
    const device = dial(url, `/v1/device/${home.id}`);
    await line.next();
    line.close();
    assert.deepEqual(await device.next(), { closed: 4004 });
    assert.equal(await refusal(url, `/v1/device/${home.id}`), 404);
  });

  it("answers a ping by itself", async () => {
    const line = await open(url, newHome());
    line.send("ping");
    assert.equal(await line.next(), "pong");
    line.close();
  });

  it("closes what sends too long a message, or text", async () => {
    const home = newHome();
    const line = await open(url, home);
    for (const bad of [Buffer.alloc(65536), "text"]) {
      const device = dial(url, `/v1/device/${home.id}`);
      const { open: number } = JSON.parse(await line.next());
      await new Promise((done) => (device.ws.readyState === 1 ? done() : (device.ws.onopen = done)));
      device.send(bad);
      assert.deepEqual(await device.next(), { closed: 4008 });
      assert.deepEqual(JSON.parse(await line.next()), { closed: number });
    }
    line.close();
  });

  it("closes what sends too much", async () => {
    const home = newHome();
    const line = await open(url, home);
    const device = dial(url, `/v1/device/${home.id}`);
    await line.next();
    await new Promise((done) => (device.ws.readyState === 1 ? done() : (device.ws.onopen = done)));
    for (let sent = 0; sent < 1500; sent += 1) device.send(Buffer.alloc(65000));
    assert.deepEqual(await device.next(), { closed: 4008 });
    line.close();
  });

  it("has no other pages", async () => {
    assert.equal((await fetch(url)).status, 200);
    for (const path of ["/v1/home/abc", "/v1/join/7KQ4M2XP", "/v1/join/0O1", `/v1/other/${newHome().id}`]) {
      assert.equal(await refusal(url, path), 404);
    }
    assert.equal((await fetch(`${url}/v1/join/7KQ`)).status, 426);
  });
});
