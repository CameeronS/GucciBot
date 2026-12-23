#!/usr/bin/env node
// Runs two copies of the real app beside each other, a home called Studio and a laptop that joins it, and drives both the
// way a user does. See docs/homes.md. The relay runs on this computer, so no account is needed, and everything else on the
// web is `stand-in.mjs`.
//   node walk-homes.mjs --exe GUCCIBOT --run FOLDER --proof FOLDER [--only WORDS] [--film]
//        [--server COMMAND]   also joins a guccibot-server that nobody joined yet, such as `ssh vm guccibot-server`. It needs
//                             GUCCIBOT_RELAY=http://127.0.0.1:8787, a way there (`ssh -R 8787:127.0.0.1:8787`), and
//                             stand-in-claude.mjs as GUCCIBOT_CLAUDE
//        [--models FOLDER]    on Windows, see native.mjs
// On Windows add --experimental-websocket. `relay/` needs an `npm ci` first.
import assert from "node:assert/strict";
import { execSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { forget, forgetSecrets, open, sleep } from "./native.mjs";
import { start } from "./stand-in.mjs";

const text = { type: "string" }, flag = { type: "boolean" };
const { values: given } = parseArgs({ options: { exe: text, run: text, proof: text, models: text, server: text, only: text, film: flag } });
const repo = join(dirname(fileURLToPath(import.meta.url)), "../../../.."), relayPort = 8787, relay = `http://127.0.0.1:${relayPort}`;
const isMac = process.platform === "darwin", results = [], began = Date.now();
let failed = 0, count = 0, studio, laptop;

const check = (what, got, wanted = true) => {
  let isFine = true;
  try { assert.deepEqual(got, wanted); } catch { isFine = false; failed++; }
  results.push({ what, isFine, ...(!isFine && { got, wanted }) });
  console.log(isFine ? "PASS" : "FAIL", what, isFine ? "" : `got ${JSON.stringify(got)} instead of ${JSON.stringify(wanted)}`);
};
/** Both windows at the same moment. */
const shots = (name, ...apps) => {
  const number = String(++count).padStart(2, "0");
  return Promise.all((apps.length ? apps : [studio, laptop]).map((app) => app.shot(join(given.proof, `${number}-${name}-${app.name}.png`))));
};
async function step(name, work) {
  if (given.only && !name.match(new RegExp(given.only, "i"))) return;
  console.log(`\n${name}`);
  const start = Date.now();
  try {
    await work();
  } catch (error) {
    failed++;
    results.push({ what: name, isFine: false, got: error.message });
    console.log("FAIL", name, error.message);
    await shots(`failed-${name.replace(/\W+/g, "-").slice(0, 40)}`).catch(() => {});
    if (/Nothing else/.test(error.message)) {
      await ended();
      process.exit(1);
    }
  }
  console.log(`  ${((Date.now() - start) / 1000).toFixed(1)} s`);
}
const eventually = async (what, look, wanted = true, ms = 20_000) => {
  let got;
  for (const start = Date.now(); Date.now() - start < ms; await sleep(100)) {
    got = await look().catch((error) => error.message);
    try { assert.deepEqual(got, wanted); break; } catch { /* Not yet. */ }
  }
  check(what, got, wanted);
};

const message = 'js:document.querySelector(\'main textarea[aria-label="Message"]\')', devices = `document.querySelector('[aria-label="Devices"]')`;
const write = async (app, words) => {
  await app.click(message);
  await app.type(words, 4);
};
const say = async (app, words) => {
  await write(app, words);
  await app.click("Send Message");
};
const bots = (app) => app.view().then((view) => view.bots.map((bot) => bot.name));
const homes = (app) => app.command("homes").then((it) => it.value);
const standing = (app) => homes(app).then(({ current, list }) => list.find((it) => it.id === current)?.standing.is);
const lines = (app) => app.js(`document.querySelector('[aria-label="Conversation"]').innerText.replace(/\\d+:\\d+( [AP]M)?/g, "").replace(/Typing…|\\s+/g, " ").trim()`);
const chat = (name) => `js:[...document.querySelectorAll('nav [aria-label] button.bot, nav button.bot')].find((it) => it.innerText.includes(${JSON.stringify(name)}))`;
const openDevices = async (app) => {
  if (await app.js(`!!${devices}`)) return;
  if (!(await app.js(`!!${app.find("Open Devices")}`))) await app.click("Settings");
  await app.click("Open Devices");
  await app.until("the page Devices", `!!${devices}`);
};
const closeDevices = async (app) => {
  for (const name of ["Close Devices", "Close Settings"]) if (await app.js(`!!${app.find(name)}`)) await app.click(name);
};
const kept = (app, file) => join(app.folder, isMac ? "home/Library/Application Support/GucciBot" : "roaming/GucciBot", file);
const closePanels = async (app) => {
  if (await app.js(`!!${app.find("Close Bot settings")}`)) await app.click("Close Bot settings");
};
const saved = (app) => JSON.parse(readFileSync(kept(app, "settings.json"), "utf8"));
/** The bot with this name, as its home and every device sees it. */
const botOf = (app, name) => app.view().then((view) => view.bots.find((it) => it.name === name));
/** How often a bot on this computer was told something with these words. */
const told = (app, words) => app.said().filter((it) => it.to === "bot" && it.words.includes(words)).length;
/** What the user picks in the next file dialog. */
const willPick = (app, file, to) => {
  rmSync(join(app.folder, "pick"), { recursive: true, force: true });
  mkdirSync(dirname(join(app.folder, "pick", to)), { recursive: true });
  file.includes("\n") ? writeFileSync(join(app.folder, "pick", to), file) : cpSync(file, join(app.folder, "pick", to));
};

const { origin } = await start(47811);
/** The Worker itself, run by Cloudflare's own runtime on this computer. */
const runRelay = async () => {
  const wrangler = join(repo, "relay/node_modules/wrangler/bin/wrangler.js"), home = join(given.run, "relay");
  mkdirSync(home, { recursive: true });
  const env = { ...process.env, HOME: home, USERPROFILE: home, WRANGLER_SEND_METRICS: "false", CI: "1" };
  for (const name of Object.keys(env)) if (/^(CLOUDFLARE|CF)_/.test(name)) delete env[name];
  const it = spawn(process.execPath, [wrangler, "dev", "--ip", "127.0.0.1", "--port", String(relayPort), "--persist-to", join(home, "state")], { cwd: join(repo, "relay"), env, stdio: "ignore" });
  for (let i = 0; !(await fetch(relay).then((it) => it.ok, () => false)); i++) {
    if (i > 150 || it.exitCode != null) throw new Error("The relay didn't start.");
    await sleep(200);
  }
  return it;
};
const bot = (id, name, color) => ({ id, name, voice: "Harper", color });
/** An old chat, so big that the bots are on their way for a few seconds. */
const trip = { thread: "trip", title: "Trip to the coast" }, tripFile = `history/first/${createHash("sha256").update(trip.thread).digest("hex")}.json`;
const oldChat = { owner: "first", thread: trip.thread, note: null, messages: [{ User: "Where did we stay?" }, ...Array.from({ length: 400 }, (_, i) => ({ Reply: `${i} ${"By the sea. ".repeat(5000)}` }))] };
const copies = {
  studio: { computer: "Studio", port: 9417, files: { [tripFile]: oldChat },
    seed: { shortcut: "Control+Alt+F9", bots: { bots: [{ ...bot("first", "Potato", 0), archivedChats: [trip] }, bot("0A0B0C0D-0000-4000-8000-000000000001", "Chef", 1)], currentId: "first" } } },
  laptop: { computer: "Travel laptop", port: 9418, x: 420, y: 160, theme: "light", seed: { shortcut: "Control+Alt+F10", bots: { bots: [bot("first", "Biscuit", 3)], currentId: "first" } } },
  fresh: { computer: "New PC", port: 9419, x: 220, y: 260, seed: null },
};
const run = async (name, more = {}) => {
  const folder = join(given.run, name);
  process.env.GUCCIBOT_STAND_IN_FILE = join(folder, "pick");
  const app = await open({ exe: given.exe, isAlone: !isMac && !given.models, folder, origin, models: given.models, name, relay, ...copies[name], ...more });
  for (let i = 0; i < 200 && !["ready", "choosing"].includes((await app.view().catch(() => null))?.phase?.is) && !more.keep; i++) await sleep(200);
  return app;
};
/** Pictures of both windows for a film, on a Mac. `film.swift` puts them side by side. */
const film = async (name, until) => {
  if (!given.film || !studio.frame) return until;
  const folder = join(given.proof, "film", name), start = Date.now();
  let isDone = false, number = 0;
  mkdirSync(folder, { recursive: true });
  until.finally(() => isDone = true).catch(() => {});
  while (!isDone) {
    const [a, b] = await Promise.all([studio, laptop].map((app) => app.frame(780)));
    const at = String(Date.now() - start).padStart(6, "0");
    writeFileSync(join(folder, `${at}-a.tiff`), a);
    writeFileSync(join(folder, `${at}-b.tiff`), b);
    number++;
  }
  console.log(`  ${number} pictures`);
  return until;
};

const relayProgram = await runRelay();
[studio, laptop] = await Promise.all([run("studio"), run("laptop")]);
const ended = async () => {
  await Promise.all([studio, laptop].map((app) => app?.close().catch(() => {})));
  relayProgram.kill();
};
process.on("SIGINT", () => ended().then(() => process.exit(1)));
for (const it of ["uncaughtException", "unhandledRejection"]) process.on(it, (error) => (console.log(error), ended().then(() => process.exit(1))));

await step("The home lets devices join, and shows a code", async () => {
  await openDevices(studio);
  check("Nobody can join before the user says so", (await homes(studio)).here.isShared, false);
  await studio.click(`js:[...document.querySelectorAll("[role=switch]")].find((it) => it.labels[0].innerText.startsWith("Other devices can join"))`);
  await eventually("It's shared", async () => (await homes(studio)).here.isShared);
  await studio.click("Add a device");
  await studio.until("the code", `!!document.querySelector(".invite-code")`);
  // This computer's addresses are in the picture with the code.
  await studio.js(`(document.querySelector(".invite img")?.style.setProperty("filter", "blur(9px)"), true)`);
  await shots("code");
  await studio.click("Cancel");
});

await step("A link opened on the laptop fills in the code, and the user joins", async () => {
  const { link } = await studio.invite();
  check("The home gives a link", link.startsWith("guccibot://join/"));
  laptop.link(link);
  await laptop.until("the page Devices", `!!${devices}`);
  await laptop.sees("Something outside GucciBot");
  check("Nothing joined by itself", (await homes(laptop)).list, []);
  await laptop.until("the code in the field", `(document.querySelector('[name="joinCode"]')?.value ?? "").length > 7`);
  // A click right away could have been meant for something else, so the page doesn't take it.
  await sleep(800);
  await laptop.click("Join");
  await eventually("The laptop is connected", () => standing(laptop), "connected");
  if (failed) throw new Error("Nothing else can work without this.");
  await closeDevices(laptop);
  await laptop.sees("Potato");
  await eventually("It shows the home's bots", () => bots(laptop), ["Potato", "Chef"]);
  await eventually("The home lists it", async () => (await homes(studio)).here.devices.map((it) => [it.name, it.isOn]), [["Travel laptop", true]]);
  await studio.sees("Travel laptop");
  await shots("joined");
  await closeDevices(studio);
  check("The laptop keeps its own look", [(await laptop.view()).theme, (await studio.view()).theme], ["light", "dark"]);
  check("Its shortcut stays its own", (await laptop.view()).shortcut !== (await studio.view()).shortcut);
  const menu = await laptop.menu();
  check("Its tray lists the home's bots", ["Potato", "Chef"].every((name) => JSON.stringify(menu).includes(name)) && !JSON.stringify(menu).includes("Biscuit"));
});

await step("A call with these bots is only on the computer it began on", async () => {
  await laptop.click("Start Hands-free");
  await laptop.until("the call", `!!${laptop.find("End Call")}`);
  check("The home isn't in it", await studio.js(`!!${studio.find("Start Hands-free")}`));
  await shots("in-a-call");
  await laptop.click("End Call");
  await laptop.until("the end of the call", `!!${laptop.find("Start Hands-free")}`);
});

await step("A reply grows on both at once", async () => {
  await say(laptop, "Tell me a story");
  const told = film("story", studio.sees("round and round", 30_000));
  told.catch(() => {});
  await Promise.all([studio, laptop].map((app) => app.sees("Once there was", 15_000)));
  const seen = [];
  for (let i = 0; i < 12; i++) {
    const [a, b] = await Promise.all([lines(studio), lines(laptop)]);
    seen.push([a.length, b.length]);
    if (i === 5) await shots("growing");
    await sleep(200);
  }
  const grew = (at) => new Set(seen.map((it) => it[at])).size > 6;
  console.log(`  letters on the home and the laptop: ${seen.map((it) => it.join("/")).join(" ")}`);
  check("It grew on the home", grew(0));
  check("It grew on the laptop", grew(1));
  check("Neither was far behind", seen.every(([a, b]) => Math.abs(a - b) <= 30));
  await told;
  await eventually("Both end with the same lines", async () => await lines(studio) === await lines(laptop));
  await shots("same-chat");
});

await step("Each has another bot open, and a draft of its own", async () => {
  await laptop.click(chat("Chef"));
  await laptop.until("Chef's chat", `document.querySelector("header").innerText.includes("Chef")`);
  await sleep(500);
  check("The home still has Potato open", await studio.js(`document.querySelector("header").innerText.includes("Potato")`));
  await write(studio, "Half a thought for Potato");
  await write(laptop, "Another one for Chef");
  await sleep(500);
  await shots("own-chats");
  const drafts = () => Promise.all([studio, laptop].map((app) => app.js(`document.querySelector('main textarea[aria-label="Message"]').value`)));
  check("Each draft is its own", await drafts(), ["Half a thought for Potato", "Another one for Chef"]);
  await laptop.click(chat("Potato"));
  await sleep(700);
  check("Also with the same bot open", await drafts(), ["Half a thought for Potato", ""]);
  await studio.click(message);
  await studio.js(`(document.activeElement.select(), document.execCommand("delete"))`);
});

await step("A question that's answered on one goes away on the other", async () => {
  await say(studio, "Pick a color for me");
  await Promise.all([studio, laptop].map((app) => app.sees("Which color should the door be?")));
  await shots("question");
  await laptop.click(`js:[...document.querySelectorAll(".question .option")].find((it) => it.innerText.includes("Green"))`);
  await sleep(500);
  if (await laptop.js(`!!document.querySelector(".question")`)) await laptop.click("Send");
  await Promise.all([studio, laptop].map((app) => app.until("the question to go", `!document.querySelector(".question")`)));
  await Promise.all([studio, laptop].map((app) => app.sees("Then it’s green.")));
  check("It went away on both, and the bot got the answer", true);
  await shots("answered");
});

await step("A picture from the laptop shows on both", async () => {
  willPick(laptop, join(repo, "rust/app/icons/icon.png"), "holiday.png");
  await laptop.click("Attach Images");
  await laptop.until("the picture in the draft", `[...document.querySelectorAll("main img")].some((it) => it.naturalWidth)`);
  check("The home's own draft has none", await studio.js(`!document.querySelector("main .composer img, main form img")`));
  await say(laptop, "What do you think of this one?");
  const shown = `[...document.querySelectorAll('[aria-label="Conversation"] img')].some((it) => it.src.includes("image") && it.naturalWidth > 1)`;
  await Promise.all([studio, laptop].map((app) => app.until("the picture in the chat", shown)));
  check("It shows in both chats", true);
  await sleep(600);
  await shots("picture");
});

await step("A new bot, its name and its picture, and deleting it, show on both", async () => {
  await laptop.click("New Bot");
  await laptop.click(`js:document.querySelector('form[aria-label="New Bot"] .entry input')`);
  await laptop.type("Gardener", 4);
  await laptop.click("Create Bot");
  for (const app of [studio, laptop]) await eventually(`${app.name} has the new bot`, () => bots(app).then((it) => it.includes("Gardener")));
  const opened = await Promise.all([studio, laptop].map((app) => app.js(`document.querySelector("header").innerText.match(/Potato|Gardener/)?.[0]`)));
  check("Only the laptop went to it", opened, ["Potato", "Gardener"]);
  await laptop.click("Bot settings");
  const name = `js:[...document.querySelectorAll("input")].find((it) => it.value === "Gardener")`;
  await laptop.click(name);
  await laptop.js(`document.activeElement.select()`);
  await laptop.type("Rosa", 4);
  await laptop.press("Enter", 13);
  for (const app of [studio, laptop]) await eventually(`${app.name} has its new name`, () => bots(app).then((it) => it.includes("Rosa") && !it.includes("Gardener")));
  willPick(laptop, join(repo, "rust/app/ui/app-icons/mac-4.webp"), "rosa.webp");
  await laptop.click("Upload image…");
  for (const app of [studio, laptop]) await app.until("its picture", `[...document.querySelectorAll("nav img")].some((it) => /icon(%2F|\\/)/i.test(it.src) && it.naturalWidth > 1)`);
  check("Its picture shows on both", true);
  willPick(laptop, "---\nname: watering\ndescription: Waters the plants on time.\n---\nWater them.\n", "watering/SKILL.md");
  const { at, bots: all } = await laptop.view(), { id } = all.find((it) => it.name === "Rosa");
  check("A skill from the laptop's disk", await laptop.js(`(window.__TAURI__.core.invoke("import_skill", ${JSON.stringify({ at, bot: id })}).then((it) => window.came = it, (why) => window.came = why), true)`));
  await eventually("The home took it", () => laptop.js("window.came"));
  await sleep(500);
  await shots("new-bot");
  await laptop.act({ do: "delete", id });
  for (const app of [studio, laptop]) await eventually(`It's gone on ${app.name}`, () => bots(app), ["Potato", "Chef"]);
  if (await laptop.js(`!!${laptop.find("Close Bot settings")}`)) await laptop.click("Close Bot settings");
});

await step("The home quits and starts again", async () => {
  await laptop.click(chat("Potato"));
  await studio.close();
  await eventually("The laptop notices", () => standing(laptop), "offline", 30_000);
  await laptop.until("the line that says so", `/Can’t reach Studio|Connecting to Studio/.test(document.querySelector(".away")?.innerText)`);
  check("The chat is still there to read", (await lines(laptop)).includes("Once there was a lighthouse"));
  await say(laptop, "Are you back yet?");
  await laptop.sees("Sends when Studio is back");
  check("The tray says so too", /Can’t reach Studio|Connecting to Studio/.test(JSON.stringify(await laptop.menu())));
  await shots("home-away", laptop);
  studio = await run("studio", { keep: true });
  await eventually("The laptop is back by itself", () => standing(laptop), "connected", 60_000);
  await studio.until("the message that waited", studio.says("Are you back yet?"));
  await eventually("The same chat on both again", async () => await lines(studio) === await lines(laptop) && (await lines(laptop)).endsWith("Got it."));
  await shots("home-back");
});

await step("The laptop goes back to its own bots, which went on", async () => {
  await openDevices(laptop);
  await laptop.click("Use this computer");
  await eventually("Its own bot shows", () => bots(laptop), ["Biscuit"]);
  await closeDevices(laptop);
  await say(laptop, "Tell me a story");
  await laptop.sees("Once there was");
  const half = await lines(laptop);
  await openDevices(laptop);
  await laptop.click("Use Studio");
  await eventually("Studio's bots again", () => bots(laptop), ["Potato", "Chef"]);
  await closeDevices(laptop);
  await say(laptop, "And this one is for Potato");
  await studio.sees("And this one is for Potato");
  await sleep(7000);
  await openDevices(laptop);
  await laptop.click("Use this computer");
  await eventually("Back again", () => bots(laptop), ["Biscuit"]);
  await closeDevices(laptop);
  const whole = await lines(laptop);
  check("Biscuit finished meanwhile", [half.includes("round and round"), whole.includes("round and round")], [false, true]);
  check("What was for Potato isn't here", !whole.includes("for Potato"));
  check("Talking works here", (await laptop.act({ do: "startDictation" })).ok);
  await laptop.act({ do: "cancelDictation" });
  await shots("own-bots");
});

await step("The home removes the laptop", async () => {
  await openDevices(laptop);
  await laptop.click("Use Studio");
  await eventually("Connected", () => standing(laptop), "connected");
  await closeDevices(laptop);
  const [device] = Object.keys(saved(studio).seats ?? {});
  check("The home remembers the laptop's place", !!device);
  await openDevices(studio);
  await studio.click("Remove Travel laptop");
  await studio.click(`js:document.querySelector("dialog .danger")`);
  await eventually("The laptop is told", () => standing(laptop), "refused");
  await laptop.until("the way to join again", `!!${laptop.find("Join again…")}`);
  await eventually("The home forgets its place", async () => Object.keys(saved(studio).seats ?? {}).length, 0);
  check("Nothing more can be done there", (await laptop.act({ do: "rename", id: "first", name: "Mine" })).ok, false);
  await shots("removed");
});

await step("It joins again with a code typed by hand, over the relay", async () => {
  await studio.click("Add a device");
  await studio.until("the code", `!!document.querySelector(".invite-code")`);
  const { here } = await homes(studio);
  await laptop.click("Join again…");
  await laptop.click(`js:document.querySelector('[name="joinCode"]')`);
  await laptop.type(here.invite.code.toLowerCase(), 20);
  await laptop.click("Join");
  await eventually("The laptop is connected", () => standing(laptop), "connected");
  await studio.sees("Travel laptop was added.");
  check("The used code is gone from the field", await laptop.js(`document.querySelector('[name="joinCode"]').value`), "");
  await shots("typed-code");
  await closeDevices(laptop);
  await closeDevices(studio);
  await eventually("The same chat again", async () => await lines(studio) === await lines(laptop));
});

await step("The laptop starts again and is still at Studio", async () => {
  await laptop.close();
  laptop = await run("laptop", { keep: true });
  await eventually("Connected", () => standing(laptop), "connected", 30_000);
  await laptop.sees("Once there was a lighthouse");
  check("With the home's bots", await bots(laptop), ["Potato", "Chef"]);
  await laptop.act({ do: "chooseTheme", theme: "dark" });
  await eventually("Its own look can still change", async () => (await laptop.view()).theme, "dark");
  check("And only there", saved(laptop).theme, "dark");
});

/** Has the laptop show its own bots, or Studio's. */
const goTo = async (home) => {
  await openDevices(laptop);
  await laptop.click(home === "this" ? "Use this computer" : "Use Studio");
};
await step("A message that waits for the home never goes to the laptop's own bot", async () => {
  const words = "Did you water the ferns?", alone = "Hello from the laptop itself";
  await laptop.click(chat("Potato"));
  await studio.close();
  await eventually("The laptop notices", () => standing(laptop), "offline", 30_000);
  await write(laptop, words);
  await laptop.press("Enter", 13);
  await laptop.sees("Sends when Studio is back");
  await shots("waits", laptop);
  await goTo("this");
  await eventually("Its own bots show", () => bots(laptop), ["Biscuit"]);
  await closeDevices(laptop);
  check("Both homes have a bot with the same id", [(await laptop.view()).current, saved(studio).bots.bots[0].id], ["first", "first"]);
  check("The field there is empty", await laptop.js(`(({ value, readOnly }) => [value, readOnly])(${message.slice(3)})`), ["", false]);
  check("Nothing says that something waits", await laptop.js(`!${laptop.says("Sends when")}`));
  await say(laptop, alone);
  await eventually("Its own bot can be talked to", async () => (await lines(laptop)).endsWith(`${alone} Biscuit Got it.`));
  check("What waits isn't in its chat", (await lines(laptop)).includes(words), false);
  await shots("waits-elsewhere", laptop);
  await goTo("studio");
  await sleep(1500);
  await shots("waits-back", laptop);
  studio = await run("studio", { keep: true });
  await eventually("The laptop is back at Studio", () => standing(laptop), "connected", 60_000);
  await closeDevices(laptop);
  await studio.until("the message that waited", studio.says(words));
  await eventually("The bot answers it", async () => (await lines(studio)).endsWith(`${words} Potato Got it.`));
  await sleep(3000);
  check("It arrived once", [(await lines(studio)).split(words).length - 1, told(studio, words)], [1, 1]);
  check("The laptop's own bot never got it", told(laptop, words), 0);
  check("What was for the laptop's bot isn't here", [(await lines(studio)).includes(alone), told(studio, alone)], [false, 0]);
  await eventually("The same chat on both", async () => await lines(studio) === await lines(laptop));
  await shots("waited");
});

// MARK: Moving the bots

const rule = "Never reply to anyone after nine", task = "Count the ferns by the window and say how many there are.", handed = "Once there was a lighthouse";
/** How often the round ran on this computer. Its report also goes along with the chat, which isn't a run. */
const runs = (app) => app.said().filter((it) => it.words.includes("This is a scheduled GucciBot round") && it.words.includes(task)).length;
/** The bot said something after these words. What it's handed of the old chat can make the stand-in say something else. */
const answered = async (app, words) => (await lines(app)).split(words)[1]?.startsWith(" Potato ") && (await botOf(app, "Potato")).activity == null;
const moving = (app) => homes(app).then((it) => it.moving?.is ?? null);
/** What Potato has, wherever it lives. */
const belongings = (app) => {
  const all = saved(app), it = all.bots.bots.find((it) => it.name === "Potato"), id = it.id;
  return { rules: it.rules?.map((it) => it.text), rounds: it.rounds?.map((it) => it.name), old: it.archivedChats?.map((it) => it.title), skills: Object.keys(all.skills?.saved ?? {}).length,
    hasIcon: existsSync(kept(app, id === "first" ? "icon.png" : `icon-${id}.png`)), hasOldChat: existsSync(kept(app, tripFile.replace("/first/", `/${id}/`))) };
};
const all = { rules: [rule], rounds: ["Ferns"], old: [trip.title], skills: 1, hasIcon: true, hasOldChat: true };
/** Nothing of a move is left on the disk. */
const isTidy = (app) => {
  const folder = kept(app, "moving"), noted = kept(app, "homes.json");
  return !(existsSync(folder) && readdirSync(folder).length) && !(existsSync(noted) && JSON.parse(readFileSync(noted, "utf8")).moving);
};
/** Where each bot lives, as this computer sees it: `null` is here. */
const livesOn = (app) => Object.fromEntries(saved(app).bots.bots.map((it) => [it.name, saved(app).livesOn?.[it.id] ?? null]));
const dialog = (app) => app.js(`document.querySelector("dialog[open] .move")?.innerText.replace(/\\s+/g, " ").trim()`);
const startMoving = async (to) => {
  await openDevices(laptop);
  await laptop.click(`Move my bots to ${to}`);
  await laptop.until("what would go", `!!document.querySelector("dialog[open] .move-ways .default")`, 10_000);
};
const move = () => laptop.click(`js:document.querySelector("dialog[open] .move-ways .default")`);
/** Until some of it has gone, but not all. */
const isSending = async () => {
  for (const start = Date.now(); Date.now() - start < 20_000; await sleep(20)) {
    const it = (await homes(laptop)).moving;
    if (it?.is === "sending" && it.part > 0) return;
    if (["finishing", "done", "failed"].includes(it?.is)) throw new Error(`It was too quick: ${it.is}`);
  }
  throw new Error("It never began.");
};
let due = 0;

await step("Potato gets a rule, a round, a picture and a skill", async () => {
  await studio.click(chat("Potato"));
  await studio.click("Bot settings");
  willPick(studio, join(repo, "rust/app/ui/app-icons/mac-4.webp"), "potato.webp");
  await studio.click("Upload image…");
  await studio.until("its picture", `[...document.querySelectorAll("nav img")].some((it) => /icon(%2F|\\/)/i.test(it.src) && it.naturalWidth > 1)`);
  willPick(studio, "---\nname: watering\ndescription: Waters the plants on time.\n---\nWater them.\n", "watering/SKILL.md");
  const { at } = await studio.view();
  await studio.js(`(window.__TAURI__.core.invoke("import_skill", ${JSON.stringify({ at, bot: "first" })}).then(() => window.came = true, (why) => window.came = why), true)`);
  await eventually("The skill is there", () => studio.js("window.came"));
  // Until it's answered, the bot is busy and can't go anywhere.
  await studio.click("Approve");
  await studio.click(`js:document.querySelector('[name="page"][value="rules"]')`);
  await studio.click("New rule");
  await studio.type(rule, 4);
  await studio.click("Add");
  await studio.sees(rule);
  await studio.click(`js:document.querySelector('[name="page"][value="rounds"]')`);
  await studio.click("Add Round");
  await studio.click(`js:document.querySelector("dialog .round-field input")`);
  await studio.type("Ferns", 4);
  await studio.click(`js:document.querySelector('[name="frequency"][value="hourly"]')`);
  // Late enough for the bots to try once and stay, before they really go.
  due = Math.ceil((Date.now() + 75_000) / 60_000) * 60_000;
  const minute = String(new Date(due).getMinutes()).padStart(2, "0");
  await studio.click("Minute");
  await studio.type(minute, 4);
  await studio.click(`js:[...document.querySelectorAll("ui-combobox-item")].find((it) => it.getClientRects().length && it.innerText.trim() === "${minute}")`);
  await studio.click(`js:document.querySelector("#round-task")`);
  await studio.type(task, 4);
  await studio.click("Schedule Round");
  await eventually("The round is on", async () => (await botOf(studio, "Potato")).rounds?.map((it) => [it.name, it.next]), [["Ferns", due]]);
  await shots("belongings");
  await closePanels(studio);
  await eventually("All of it is saved", async () => belongings(studio), all);
});

await step("Studio quits while its bots are on their way, and they stay", async () => {
  await startMoving("this computer");
  await shots("move-dialog", laptop);
  const words = await dialog(laptop);
  console.log(`  ${words}`);
  for (const it of ["Move your bots to this computer?", "Potato and Chef go there with all chats, also the archived ones", "From then on they work only on this computer, each in a new conversation that knows the old one.",
    "Studio keeps a copy of them and their chats, for you to read.", "Files in the bots’ folders stay on Studio."]) check(`It says “${it}”`, words.includes(it));
  check("It doesn't warn of what isn't so", /Sign-ins|Secrets|time zone|live on another/.test(words), false);
  await move();
  await isSending();
  await shots("moving");
  check("Nobody can talk to them meanwhile", (await studio.view()).phase.is, "loading");
  await studio.close();
  const quit = Date.now();
  await eventually("The move ends", () => moving(laptop), "failed", 60_000);
  console.log(`  after ${Math.round((Date.now() - quit) / 1000)} s`);
  await laptop.sees("Your bots didn’t move, and nothing has changed");
  await shots("move-failed", laptop);
  studio = await run("studio", { keep: true });
  await eventually("The laptop is back at Studio", () => standing(laptop), "connected", 60_000);
  check("They live on Studio", livesOn(studio), { Potato: null, Chef: null });
  check("The laptop only has its own", livesOn(laptop), { Biscuit: null });
  check("Potato still has everything", belongings(studio), all);
  await laptop.click("OK");
  await laptop.until("the note to go", `!document.querySelector(".moving")`);
  await closeDevices(laptop);
  await say(laptop, "Still there?");
  await eventually("Potato answers there", async () => (await lines(studio)).endsWith("Still there? Potato Got it."));
  await eventually("Nothing of it is left", async () => isTidy(studio) && isTidy(laptop));
});

await step("The bots move to the laptop, while a round is due", async () => {
  await startMoving("this computer");
  check("The round hasn't run yet", [Date.now() < due - 2000, runs(studio), runs(laptop)], [true, 0, 0]);
  await sleep(Math.max(0, due - Date.now() - 1200));
  await move();
  await isSending();
  await sleep(Math.max(0, due + 50 - Date.now()));
  check("It's due while they're on their way", ["packing", "sending", "finishing"].includes(await moving(laptop)));
  await eventually("They arrive", () => moving(laptop), "done", 60_000);
  await laptop.sees("Your bots live on this computer now");
  check("The laptop went to them", (await homes(laptop)).current, "this");
  await eventually("They're there with its own one", () => bots(laptop).then((it) => it.sort()), ["Biscuit", "Chef", "Potato"]);
  await shots("moved");
  check("They live on the laptop", livesOn(laptop), { Biscuit: null, Potato: null, Chef: null });
  check("Potato has everything there", belongings(laptop), all);
  await laptop.click("OK");
  await closeDevices(laptop);
  await laptop.click(chat("Potato"));
  await laptop.sees(handed);
  await laptop.until("its picture", `[...document.querySelectorAll("nav img")].some((it) => /icon(%2F|\\/)/i.test(it.src) && it.naturalWidth > 1)`);
  await eventually("The round ran", async () => runs(laptop), 1);
  await eventually("Potato is done with it", async () => (await botOf(laptop, "Potato")).rounds[0].history?.length, 1);
  await say(laptop, "Do you remember me?");
  await eventually("Potato answers there", () => answered(laptop, "Do you remember me?"));
  const asked = laptop.said().filter((it) => it.to === "bot" && it.words.includes("Do you remember me?"));
  check("It was handed the old chat, once", [asked.length, asked[0]?.words.includes(handed), asked[0]?.words.includes("Did you water the ferns?")], [1, true, true]);
  check("The bot on Studio heard nothing of it", told(studio, "Do you remember me?"), 0);
  await shots("answers-there");
});

await step("Studio keeps a copy that says where they live", async () => {
  check("They live on the laptop now", livesOn(studio), { Potato: "Travel laptop", Chef: "Travel laptop" });
  await studio.sees("This is a copy of Potato");
  await studio.sees("Potato’s own chat and rounds are on Travel laptop. To use them here, join that computer under Settings → Devices.");
  check("Its chat can still be read", (await lines(studio)).includes(handed));
  await studio.click("Bot settings");
  await studio.click(`js:document.querySelector('[name="page"][value="rounds"]')`);
  await studio.sees("Runs on Travel laptop");
  check("Nobody can run it from there", await studio.js(`!${studio.find("Run Now")}`));
  await laptop.click("Bot settings");
  await laptop.click(`js:document.querySelector('[name="page"][value="rounds"]')`);
  await laptop.sees("Run history");
  await shots("copy-and-round");
  await Promise.all([closePanels(studio), closePanels(laptop)]);
  // Rounds are looked at every few seconds.
  await sleep(Math.max(0, due + 20_000 - Date.now()));
  check("The round ran once, on the laptop only", [runs(laptop), runs(studio)], [1, 0]);
  const [round] = (await botOf(laptop, "Potato")).rounds;
  check("The next one is an hour later", round.next, due + 3_600_000);
  await eventually("Nothing of the move is left", async () => isTidy(studio) && isTidy(laptop));
});

await step("Studio quits while the bots are coming back, and they stay on the laptop", async () => {
  await startMoving("Studio");
  const words = await dialog(laptop);
  console.log(`  ${words}`);
  check("It says who goes", ["Move your bots to Studio?", "Biscuit", "Potato", "Chef", "This computer keeps a copy of them"].filter((it) => !words.includes(it)), []);
  await shots("back-dialog", laptop);
  await move();
  await isSending();
  await studio.close();
  const quit = Date.now();
  await eventually("The move ends", () => moving(laptop), "failed", 60_000);
  console.log(`  after ${Math.round((Date.now() - quit) / 1000)} s`);
  await laptop.sees("Your bots didn’t move, and nothing has changed");
  await shots("back-failed", laptop);
  check("They live on the laptop", livesOn(laptop), { Biscuit: null, Potato: null, Chef: null });
  await laptop.click("OK");
  await closeDevices(laptop);
  await say(laptop, "Are you still here?");
  await eventually("Potato answers there", async () => (await lines(laptop)).endsWith("Are you still here? Potato Got it."));
  studio = await run("studio", { keep: true });
  check("Studio still has copies", livesOn(studio), { Potato: "Travel laptop", Chef: "Travel laptop" });
});

await step("The bots move back to Studio", async () => {
  await openDevices(laptop);
  await laptop.until("Studio", `!!${laptop.find("Move my bots to Studio")}`, 60_000);
  await startMoving("Studio");
  await move();
  await eventually("They arrive", () => moving(laptop), "done", 60_000);
  await laptop.sees("Your bots live on Studio now");
  await eventually("The laptop went to them", async () => (await homes(laptop)).current !== "this" && standing(laptop), "connected");
  await laptop.click("OK");
  await closeDevices(laptop);
  check("They live on Studio, with the laptop's own", livesOn(studio), { Potato: null, Chef: null, Biscuit: null });
  check("The laptop has copies", livesOn(laptop), { Biscuit: "Studio", Potato: "Studio", Chef: "Studio" });
  check("Potato is Studio's first bot again", saved(studio).bots.bots.find((it) => it.name === "Potato").id, "first");
  check("It has everything", belongings(studio), all);
  await Promise.all([studio, laptop].map((app) => app.click(chat("Potato"))));
  await studio.sees("Are you still here?");
  check("Studio doesn't call it a copy any more", await studio.js(`!${studio.says("This is a copy of Potato")}`));
  await say(studio, "Welcome home");
  await eventually("It answers there", () => answered(studio, "Welcome home"));
  const asked = studio.said().filter((it) => it.to === "bot" && it.words.includes("Welcome home"));
  check("It knows what was said on the laptop", [asked.length, asked[0]?.words.includes("Are you still here?")], [1, true]);
  await eventually("The same chat on both", async () => await lines(studio) === await lines(laptop));
  const whole = await lines(studio);
  check("Each message is there once", ["Did you water the ferns?", "Do you remember me?", "Are you still here?", "Welcome home"].map((it) => whole.split(it).length - 1), [1, 1, 1, 1]);
  check("The round still ran once", runs(laptop) + runs(studio), 1);
  await eventually("Nothing of the move is left", async () => isTidy(studio) && isTidy(laptop));
  await shots("moved-back");
});

if (given.server) await step("A server is the home, and the first device chooses who runs the bots", async () => {
  const fresh = await run("fresh"), server = (...args) => execSync([given.server, ...args.map((it) => `"${it}"`)].join(" "), { encoding: "utf8" });
  try {
    await fresh.sees("Where should your bots live?");
    await shots("first-start", fresh);
    await fresh.click(`js:[...document.querySelectorAll(".option")].find((it) => it.innerText.includes("On a server"))`);
    const code = server("invite").match(/\b[0-9A-Z]{4}-[0-9A-Z]{4}\b/)?.[0];
    check("The server gives a code", !!code);
    await fresh.click(`js:document.querySelector('[name="joinCode"]')`);
    await fresh.type(code, 20);
    await shots("server-code", fresh);
    await fresh.click("Connect");
    await eventually("Connected to the server", () => standing(fresh), "connected", 30_000);
    await fresh.sees("Choose a provider");
    await fresh.until("Claude Code on the server is ready", `!!document.querySelector('[name="provider"][value="claude"]:checked')`);
    await shots("server-provider", fresh);
    await fresh.click("Start");
    await fresh.until("a chat", `!!document.querySelector('main textarea[aria-label="Message"]:not([readonly])')`, 60_000);
    await say(fresh, "Tell me a story");
    await fresh.sees("round and round", 40_000);
    check("A bot on the server answers", true);
    await shots("server-chat", fresh);
    check("The server lists it", server("devices").includes("New PC"));
    server("remove", "New PC");
    await eventually("The server removes it", () => standing(fresh), "refused");
  } finally {
    await shots("server-last", fresh).catch(() => {});
    await fresh.close();
  }
});

await step("Nothing about codes or keys is in a log", async () => {
  for (const app of [studio, laptop]) check(`${app.name}'s log has no code or link`, !/guccibot:\/\/join|[0-9A-Z]{4}-[0-9A-Z]{4}\b/.test(readFileSync(join(app.folder, isMac ? "home/Library/Application Support/GucciBot" : "roaming/GucciBot", "logs/guccibot.log"), "utf8")));
});

await ended();
mkdirSync(given.proof, { recursive: true });
writeFileSync(join(given.proof, "walk.json"), JSON.stringify(results, null, 2));
if (!failed) for (const name of Object.keys(copies)) forget(join(given.run, name));
forgetSecrets();
console.log(`\n${results.length - failed} of ${results.length} checks passed in ${Math.round((Date.now() - began) / 1000)} s.`);
process.exit(failed ? 1 : 0);
