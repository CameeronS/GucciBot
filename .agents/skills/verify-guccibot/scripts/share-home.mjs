#!/usr/bin/env node
// Runs one copy of the real app for a test between two computers, with the stand-ins, and tells how to join it. Both
// computers have to be on the same network or VPN, as no relay is used. Ctrl+C ends the copy and throws its folder away.
//   node share-home.mjs --exe GUCCIBOT --run FOLDER                a home called Studio. Enter gives another link
//   node share-home.mjs --exe GUCCIBOT --run FOLDER --join LINK    a laptop that joins it
// With --keep the folder stays when the copy ends, and the next start with --keep goes on with it: the same bots, chats
// and devices. Only for the home.
// On Windows add --experimental-websocket, see SKILL.md.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { forget, forgetSecrets, open, sleep } from "./native.mjs";
import { start } from "./stand-in.mjs";

const text = { type: "string" };
const { values: given } = parseArgs({ options: { exe: text, run: text, models: text, join: text, keep: { type: "boolean" } } });
const name = given.join ? "laptop" : "studio", folder = join(given.run, name);
const bots = { bots: [{ id: "first", name: "Biscuit", voice: "Harper", color: 3 }], currentId: "first" };
const isAgain = !!given.keep && existsSync(folder);
const { origin } = await start(0);
const app = await open({
  exe: given.exe, folder, origin, models: given.models, name, relay: "http://127.0.0.1:9", port: 9420, keep: isAgain,
  // A copy that only joins needs no way in, so the firewall asks nothing.
  isAlone: process.platform !== "darwin" && !given.models && !!given.join,
  ...(given.join ? { computer: "Travel laptop", x: 420, y: 160, theme: "light", seed: { bots } } : { computer: "Studio" }),
});
let isEnding = false;
const end = async (code) => {
  if (isEnding) return;
  isEnding = true;
  await app.close();
  if (!given.keep) {
    forget(folder);
    forgetSecrets();
  }
  process.exit(code);
};
for (const it of ["SIGINT", "SIGTERM"]) process.on(it, () => end(0));
for (const it of ["uncaughtException", "unhandledRejection"]) process.on(it, (error) => (console.error(error), end(1)));
app.app.once("exit", () => end(0));

const told = async (what, given) => {
  const { ok, value, why } = await app.command(what, given);
  if (!ok) throw new Error(why);
  return value;
};
const until = async (what, look) => {
  for (const start = Date.now(); !(await look()); await sleep(200)) if (Date.now() - start > 30_000) throw new Error(`Never happened: ${what}`);
};
await until("the start", async () => (await app.view()).phase.is === "ready");
if (given.join) {
  await told("join_home", { code: given.join });
  await until("joining", async () => ["joined", "failed"].includes((await told("homes")).joining?.is));
  const { joining } = await told("homes");
  if (joining.is === "failed") throw new Error(JSON.stringify(joining));
  await told("use_home", { id: joining.id });
  await until("the connection", async () => (await told("homes")).list.some((it) => it.id === joining.id && it.standing.is === "connected"));
  console.log("Joined, and shows the bots of the other computer.");
} else {
  await told("share_here", { on: true });
  const invite = async () => {
    const { ok, link, why } = await app.invite();
    console.log(ok ? `Join with this link, once and soon:\n${link}` : why);
  };
  await invite();
  process.stdin.on("data", invite);
}
console.log("Ctrl+C ends this.");
