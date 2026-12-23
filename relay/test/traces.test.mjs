// What the account server leaves behind: on disk, in its log and in its answers.
import { it } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { addHome, call, enter, hear, mailbox, signIn, wrong } from "./people.mjs";

/** Runs the Worker as its own program, with all it writes to the console and to disk. */
async function watched(test, vars) {
  const folder = await mkdtemp(join(tmpdir(), "guccibot-account-"));
  const node = spawn("node", [fileURLToPath(new URL("serve.mjs", import.meta.url)), JSON.stringify(vars), JSON.stringify(folder)], { env: { ...process.env, WRANGLER_LOG: "debug" } });
  let log = "";
  for (const stream of [node.stdout, node.stderr]) stream.on("data", (data) => (log += data));
  const url = await new Promise((done) => createInterface(node.stdout).on("line", (line) => /^http:\/\/\S+$/.test(line) && done(line)));
  const stop = () => new Promise((done) => (node.on("exit", done), node.stdin.end()));
  test.after(async () => {
    if (node.exitCode === null) await stop();
    await rm(folder, { recursive: true, force: true });
  });
  return { url, stop, folder, log: () => log };
}

/** All bytes that the objects have on disk, and their rows as text. */
async function kept(folder) {
  const files = (await readdir(folder, { recursive: true })).filter((name) => /\.sqlite(-wal)?$/.test(name));
  const bytes = Buffer.concat(await Promise.all(files.map((name) => readFile(join(folder, name))))).toString("latin1");
  const rows = files.filter((name) => /Account.*\.sqlite$/.test(name) && !name.includes("metadata")).flatMap((name) => {
    const database = new DatabaseSync(join(folder, name), { readOnly: true });
    const tables = database.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all();
    const all = tables.flatMap(({ name }) => {
      const every = database.prepare(`SELECT * FROM "${name}"`);
      // Times are too big for a number.
      every.setReadBigInts(true);
      return every.all();
    });
    database.close();
    return all.map((row) => Object.values(row).map((value) => (value instanceof Uint8Array ? Buffer.from(value).toString("latin1") : String(value))).join(" "));
  });
  return { bytes, rows };
}

it("keeps no code or token in what it stores, logs or answers, and nothing of a deleted account", async (test) => {
  const box = await mailbox();
  test.after(box.stop);
  const worker = await watched(test, box.vars);
  const { url, folder } = worker;
  const email = "secret@example.com";
  const answers = [];
  const { request, text } = await call(url, "POST", "/codes", { body: { email } });
  answers.push(text);
  const pending = box.codeFor(email);
  const device = await signIn(url, box, email);
  const { token } = device;
  const home = await addHome(url, token);
  const line = hear(url, home.token);
  await line.next();
  answers.push((await call(url, "POST", "/asks", { token, body: { home: home.id } })).text, (await call(url, "GET", "/me", { token })).text, JSON.stringify(await line.next()));
  answers.push((await enter(url, request, wrong(pending))).text);
  const secrets = { pending, used: box.codeFor(email), request, token, home: home.token, ticket: home.ticket };
  const find = (where) => Object.entries(secrets).filter(([, secret]) => where.includes(secret) || where.includes(secret.split(".")[1] ?? secret)).map(([name]) => name);
  // The first answer is the only one with a secret in it: the request, for the device that asked.
  assert.deepEqual(answers.map(find), [["request"], [], [], [], []]);

  const before = await kept(folder);
  assert.ok(before.rows.some((row) => row.includes(email) && row.includes(home.id)), "the test finds what is stored");
  assert.deepEqual(find(before.bytes + before.rows.join()), []);

  assert.equal((await call(url, "DELETE", "/me", { token })).status, 200);
  assert.deepEqual(await line.next(), { closed: 4010 });
  for (const over of [token, home.token]) assert.equal((await call(url, "GET", "/me", { token: over })).status, 401);
  assert.equal((await enter(url, request, pending)).status, 410, "a code from before is gone too");
  const now = await kept(folder);
  assert.deepEqual([now.rows.filter((row) => row.includes(email) || row.includes(home.id)), now.bytes.includes(email)], [[], false]);
  const again = await signIn(url, box, email);
  assert.deepEqual((await call(url, "GET", "/me", { token: again.token })).homes, [], "signing in again starts empty");
  await worker.stop();
  assert.deepEqual(find(worker.log()), []);
  assert.ok(!worker.log().includes(email));
});

it("writes mails to the console on this computer when told to", async (test) => {
  const worker = await watched(test, { MAIL_URL: "console" });
  assert.equal((await call(worker.url, "GET", "")).signIn, true);
  const { request } = await call(worker.url, "POST", "/codes", { body: { email: "ada@example.com" } });
  const code = () => /ada@example\.com: (\d{6}) is/.exec(worker.log())?.[1];
  for (let waits = 0; waits < 50 && !code(); waits += 1) await new Promise((done) => setTimeout(done, 100));
  assert.equal((await enter(worker.url, request, code())).status, 200);
});
