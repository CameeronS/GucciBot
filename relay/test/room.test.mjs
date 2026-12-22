import { after, before, describe, it } from "node:test";
import assert from "node:assert/strict";
import { network } from "../src/network.mjs";
import { dial, numbered, refusal } from "./callers.mjs";
import { serve } from "./serve.mjs";

describe("a room for joining", { concurrency: true }, () => {
  let url, stop;
  before(async () => ({ url, stop } = await serve()));
  after(() => stop());

  it("has one host, and lets guests in while it's there", async () => {
    assert.equal(await refusal(url, "/v1/join/7KQ"), 404);
    const host = dial(url, "/v1/host/7KQ");
    assert.equal(await host.next(), '{"ready":true}');
    assert.equal(await refusal(url, "/v1/host/7KQ"), 409);
    const guest = dial(url, "/v1/join/7KQ");
    const { open: number } = JSON.parse(await host.next());
    host.send(numbered(number, "welcome"));
    assert.equal(String(await guest.next()), "welcome");
    host.close();
    assert.deepEqual(await guest.next(), { closed: 4004 });
    assert.equal(await refusal(url, "/v1/join/7KQ"), 404);
  });

  it("lets one address join only so often", async () => {
    const answers = [];
    for (let tries = 0; tries < 11; tries += 1) answers.push(await refusal(url, "/v1/join/222", "192.0.2.1"));
    assert.deepEqual(answers, [...Array(10).fill(404), 429]);
    assert.equal(await refusal(url, "/v1/join/222", "192.0.2.2"), 404);
  });

  it("closes after a few tries, wherever they come from", async () => {
    const host = dial(url, "/v1/host/ABC");
    await host.next();
    const answers = [];
    for (let tries = 0; tries < 11; tries += 1) answers.push(await refusal(url, "/v1/join/ABC"));
    assert.deepEqual(answers, [...Array(10).fill(101), 429]);
    assert.equal(await refusal(url, "/v1/join/ABC"), 404);
    let last;
    do last = await host.next();
    while (typeof last === "string");
    assert.deepEqual(last, { closed: 4029 });
  });

  it("is over by itself when the home forgot to close it", async () => {
    const short = await serve({ ROOM_SECONDS: 0.5 });
    const host = dial(short.url, "/v1/host/ABC");
    await host.next();
    await new Promise((done) => setTimeout(done, 700));
    assert.equal(await refusal(short.url, "/v1/join/ABC"), 404);
    assert.deepEqual(await host.next(), { closed: 4004 });
    await short.stop();
  });
});

it("counts a whole IPv6 network as one address", () => {
  assert.equal(network("192.0.2.7"), "192.0.2.7");
  assert.equal(network("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2");
  assert.equal(network("2001:db8:1:2::9"), "2001:db8:1:2");
  assert.equal(network("2001:db8::9"), "2001:db8:0:0");
  assert.equal(network("::1"), "0:0:0:0");
});
