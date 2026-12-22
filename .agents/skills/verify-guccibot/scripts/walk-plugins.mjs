#!/usr/bin/env node
// Walks through every plugin in the real app on Windows the way a user does: onboarding, connect, connected, trouble,
// Reconnect and Disconnect. Everything on the web is `stand-in.mjs`, so no account is needed or touched.
//   node --experimental-websocket walk-plugins.mjs --exe GUCCIBOT.EXE --models FOLDER --run FOLDER --proof FOLDER [--ffmpeg FFMPEG.EXE] [--before OLD.EXE]
// With --before, an older build (with src/stand_in.rs) connects everything its own way first, and the walk starts from what it left.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { forgetSecrets, open, sleep } from "./native.mjs";
import { modes, set, start, things } from "./stand-in.mjs";

const { values: given } = parseArgs({ options: Object.fromEntries(["exe", "models", "run", "proof", "ffmpeg", "before"].map((name) => [name, { type: "string" }])) });
const { origin } = await start(47811), chef = "0A0B0C0D-0000-4000-8000-000000000001";
const results = [];
let app, failed = 0;

const check = (what, got, wanted = true) => {
  let isFine = true;
  try { assert.deepEqual(got, wanted); } catch { isFine = false; failed++; }
  results.push({ what, isFine, ...(!isFine && { got, wanted }) });
  console.log(isFine ? "PASS" : "FAIL", what, isFine ? "" : `got ${JSON.stringify(got)} instead of ${JSON.stringify(wanted)}`);
};
const log = () => fetch(`${origin}/log`).then((it) => it.json());
const shot = (name) => app.shot(join(given.proof, `${name}.png`));
const ready = async () => {
  for (let i = 0; i < 400 && (await app.view().catch(() => null))?.phase.is !== "ready"; i++) await sleep(300);
  await app.until("the chat", `!!document.querySelector('main textarea[aria-label="Message"]')`);
  await sleep(500);
};
const field = async (name, text) => {
  await app.click(`js:document.querySelector('dialog input[name="${name}"]')`);
  await app.type(text, 4);
};
const pick = (value) => app.click(`js:document.querySelector('dialog input[type="radio"][value="${value}"]')`);
const card = (id) => app.js(`document.querySelector("#plugin-${id}").innerText.replace(/\\s+/g, " ")`);
const plugins = async () => {
  if (!(await app.js(`!!document.querySelector("#plugin-notion")`))) await app.click((await app.js(`!!${app.find("All plugins")}`)) ? "All plugins" : "Plugins");
  await app.until("the list of plugins", `!!document.querySelector("#plugin-notion")`);
};
/** Everything the app saved in files. No token may be in there but T3 Code's, which always had a file of its own. */
const saved = () => readFileSync(join(given.run, "roaming/GucciBot/settings.json"), "utf8") + readFileSync(join(given.run, "roaming/GucciBot/logs/guccibot.log"), "utf8");

async function step(name, work) {
  console.log(`\n${name}`);
  try {
    await work();
  } catch (error) {
    failed++;
    results.push({ what: name, isFine: false, got: error.message });
    console.log("FAIL", name, error.message);
    await shot(`failed-${name.replace(/\W+/g, "-")}`).catch(() => {});
    if (await app.js(`!!document.querySelector("dialog[open]")`)) await app.press("Escape", 27);
    await app.press("Escape", 27);
    modes.google = modes.microsoft = modes.notion = modes.t3 = modes.studio = modes.laptop = modes.elevenlabs = "ok";
  }
}

const connectOutlook = async (name) => {
  await app.click("Connect Outlook");
  await app.sees("Register an app at Microsoft");
  await shot(`${name}-1-register`);
  await app.click("I have an app");
  await field("client", "not-an-id");
  await app.sees("That isn’t an ID");
  await shot(`${name}-2-wrong-id`);
  await app.js(`document.querySelector('dialog input[name="client"]').select()`);
  await app.type(things.outlookClient, 2);
  await app.sees("That’s an ID");
  await shot(`${name}-2-id`);
  await app.click("Next");
  await app.sees("What may bots do?");
  await shot(`${name}-3-access`);
};

async function fresh() {
  await step("Nothing is connected", async () => {
    await app.click("Plugins");
    await plugins();
    await sleep(800);
    await shot("00-plugins");
    for (const id of ["t3code", "notion", "gmail", "outlook", "elevenlabs"]) check(`${id} offers Connect`, /Connect/.test(await card(id)));
  });

  await step("T3 Code", async () => {
    await app.click("Connect T3 Code");
    await app.sees("t3 auth pairing create");
    await shot("10-t3code-1");
    modes.t3 = "decline";
    await app.click("Open T3 Code");
    await app.sees("Finish in your browser");
    await shot("11-t3code-2-waiting");
    await app.until("the refusal", `!!document.querySelector("dialog .trouble-note")`);
    await shot("12-t3code-refused");
    modes.t3 = "ok";
    await app.click("Try again");
    await app.sees("T3 Code is connected");
    await shot("13-t3code-done");
    await app.click("Manage");
    await app.click("Link a computer…");
    await field("server", `${origin}/connect`);
    await field("code", "WRONG2");
    await app.click("Link");
    await app.until("the wrong code", `!!document.querySelector("dialog .trouble-note")`);
    await shot("14-link-wrong-code");
    await app.js(`document.querySelector('dialog input[name="code"]').select()`);
    await app.type(things.pairCode, 20);
    await app.click("Link");
    await app.sees("Mac Studio is linked");
    await shot("15-link-done");
    await app.click("Done");
    await app.click("Link a computer…");
    await pick("address");
    await field("url", `${origin}/laptop`);
    await field("secret", things.laptop.secret);
    await shot("16-link-address");
    await app.click("Link");
    await app.sees("Travel laptop is linked");
    await app.click("Done");
    await sleep(800);
    await shot("17-t3code-manage");
    const view = await app.view();
    check("T3 Code and both computers are connected", [view.isConnected, view.environments.map((it) => [it.name, it.online])], [true, [["Mac Studio", true], ["Travel laptop", true]]]);
    check("no secret of a computer is in what the page gets", /secret/i.test(JSON.stringify(view.environments)), false);
  });

  await step("Notion", async () => {
    await plugins();
    await app.click("Connect Notion");
    await app.sees("Which bot is it for?");
    await shot("20-notion-1-bot");
    await app.click("Next");
    await shot("21-notion-2-access");
    await app.click("Next");
    await field("token", "ntn_wrong");
    await app.click("Connect");
    await app.until("the refusal", `!!document.querySelector("dialog .trouble-note")`);
    await shot("22-notion-3-wrong-token");
    await field("token", things.notionToken);
    await app.click("Connect");
    await app.sees("Notion is connected");
    await app.sees("Potato Kitchen");
    await shot("23-notion-done");
    await app.click("Manage");
    // The other bot gets everything, through the browser.
    await app.click(`js:[...document.querySelectorAll('[aria-label="Chef"] button')].find((it) => it.textContent.startsWith("Connect"))`);
    await pick("whole");
    await shot("24-notion-whole");
    await app.click("Sign in with Notion");
    await app.sees("Finish in your browser");
    await shot("25-notion-waiting");
    await app.sees("Notion is connected");
    await app.click("Done");
    await sleep(400);
    await shot("26-notion-manage");
  });

  await step("Gmail", async () => {
    await plugins();
    await app.click("Connect Gmail");
    for (const [i, heading] of ["Make a Google project", "Turn on the Gmail API", "Fill in the sign-in page", "Publish it", "Create a client"].entries()) {
      await app.sees(heading);
      await shot(`30-gmail-${i + 1}`);
      await app.click("Next");
    }
    await app.sees("Choose the file you downloaded");
    await shot("30-gmail-6");
    await app.click("Choose file…");
    await app.sees("Finish in your browser");
    await shot("31-gmail-waiting");
    await app.sees("Gmail is connected");
    await shot("32-gmail-done");
    await app.click("Manage");
    await sleep(400);
    await shot("33-gmail-manage");
  });

  await step("Outlook", async () => {
    await plugins();
    await connectOutlook("40-outlook");
    modes.delay = 60_000;
    await app.click("Sign in with Microsoft");
    await app.sees("Finish in your browser");
    await shot("41-outlook-waiting");
    await app.click("Cancel");
    await app.sees("What may bots do?");
    modes.delay = 1200;
    await app.click("Sign in with Microsoft");
    await app.sees("Outlook is connected");
    await shot("42-outlook-done");
    const page = (await log()).filter((it) => it.what === "sign-in page" && it.service === "microsoft").at(-1);
    check("Outlook asks only to read at first, with no secret", [page.scope, page.redirect, page.hasSecret], ["offline_access User.Read Mail.Read Calendars.Read", "http://localhost", false]);
    await app.click("Manage");
    await sleep(400);
    await shot("43-outlook-manage");
  });

  await step("ElevenLabs", async () => {
    await plugins();
    await app.click("Connect ElevenLabs");
    await field("voice", "21m00Tcm4TlvDq8ikWAM");
    await shot("50-elevenlabs-1");
    await app.click("Next");
    await field("key", things.elevenLabsKey);
    await shot("51-elevenlabs-2");
    await app.click("Save and turn on");
    await app.sees("ElevenLabs is on");
    await shot("52-elevenlabs-done");
    await app.click("Done");
    await app.click("Manage ElevenLabs");
    await sleep(400);
    await shot("53-elevenlabs-manage");
  });
}

/** The older build, with its own pages. */
async function connectTheOldWay() {
  await ready();
  await app.click("Settings");
  await app.shot(join(given.proof, "before-1-settings.png"));
  await app.click("Connect…");
  await app.until("T3 Code", `[...document.querySelectorAll(".connected")].some((it) => it.textContent.trim() === "Connected")`);
  for (const name of ["studio", "laptop"]) {
    await app.click("Link machine");
    await app.click(`js:document.querySelector('input[value="direct"]')`);
    for (const [input, text] of [["url", `${origin}/${name}`], ["secret", things[name].secret]]) {
      await app.click(`js:document.querySelector('.env-link-form input[name="${input}"]')`);
      await app.type(text, 1);
    }
    await app.click(`js:document.querySelector(".env-link-form button.primary")`);
    await app.sees(things[name].name);
  }
  await app.click(`js:[...document.querySelectorAll(".mail-settings button")].find((it) => it.textContent.startsWith("Connect"))`);
  await app.sees("you@example.com");
  await app.click(`js:document.querySelector('.mail-settings input[aria-label="Address or domain"]')`);
  await app.type("anna@example.com", 1);
  await app.press("Enter", 13);
  await app.shot(join(given.proof, "before-2-settings-connected.png"));
  await app.press("Escape", 27);
  await app.click("Bot settings");
  await app.click(`js:document.querySelector('.credentials input[type="password"]')`);
  await app.type(things.notionToken, 1);
  await app.press("Enter", 13);
  await app.sees("Selected pages");
  await app.act({ do: "setBotHome", bot: chef, environment: things.studio.id });
  await sleep(1500);
  await app.shot(join(given.proof, "before-3-notion.png"));
}

const upgraded = () => step("Nothing has to be connected again", async () => {
  const signIns = (await log()).filter((it) => it.what === "sign-in page").length;
  await app.click("Plugins");
  await plugins();
  await sleep(2500);
  await shot("90-upgraded-plugins");
  const view = await app.view();
  check("T3 Code, Gmail and what it watches, and both computers are still there", [view.isConnected, view.mail.gmail.account, view.mail.gmail.watches, view.mail.gmail.withheld, view.environments.map((it) => [it.name, it.online])],
    [true, { is: "connected", what: "you@example.com" }, [{ from: "anna@example.com" }], [], [["Mac Studio", true], ["Travel laptop", true]]]);
  check("Chef still lives on Mac Studio", view.bots.find((it) => it.id === chef).home, things.studio.id);
  check("Potato still has Notion", /Potato/.test(await card("notion")) && /Manage/.test(await card("notion")));
  await app.click("Manage Notion");
  await sleep(400);
  await shot("91-upgraded-notion");
  check("with the same pages", await app.js(app.says("Selected pages")));
  check("and nobody was sent to a browser", (await log()).filter((it) => it.what === "sign-in page").length, signIns);
  await ask("What does Anna want in Gmail?", "Anna Berg asks");
  await shot("92-upgraded-gmail");
  check("Gmail still answers", (await log()).some((it) => it.what === "search" && it.service === "gmail"));
});

const ask = async (words, answer) => {
  for (let i = 0; i < 3 && (await app.js(`!!document.querySelector(".app-settings, .bot-panel")`)); i++) await app.press("Escape", 27);
  await app.click(`js:document.querySelector('main textarea[aria-label="Message"]')`);
  await app.type(words, 25);
  await app.press("Enter", 13);
  if (answer) await app.sees(answer, 60_000);
};

async function use() {
  await step("Outlook in chat", async () => {
    await ask("Check Outlook, what does Anna want?", "Anna Berg asks");
    await sleep(1000);
    await shot("60-outlook-answer");
    const { cards } = (await app.view()).mail;
    check("with read access there's an answer and no draft", cards.map((it) => [it.service, it.note.is]), [["outlook", "answer"]]);
    await app.sees("GucciBot may only read Outlook. Allow changes in Plugins.");
    const heard = app.said().filter((it) => it.to === "bot").map((it) => it.words).join("\n");
    check("no bot ever got the mail", /canal|evil@example|Lunch on Friday/.test(heard), false);
    check("the reader got it between marks", /<<<MAIL-[0-9a-f]+[\s\S]*canal[\s\S]*>>>MAIL-/.test(app.said().find((it) => it.to === "reader").words));
  });

  await step("Sending is a choice, and then a click", async () => {
    await app.click("Plugins");
    await plugins();
    await app.click("Manage Outlook");
    await app.click(`js:document.querySelector('.options input[value="write"]')`);
    await sleep(500);
    await shot("62-outlook-more-access");
    await app.until("the new access", `document.querySelector('.options input[value="write"]').checked && !document.querySelector(".plugin-waits")`);
    check("Microsoft is asked for more only now", (await log()).filter((it) => it.what === "sign-in page" && it.service === "microsoft").at(-1).scope, "offline_access User.Read Mail.Read Calendars.Read Mail.Send Calendars.ReadWrite");
    await ask("Check Outlook once more, what does Anna want?", "Send this email?");
    await sleep(900);
    await shot("61-outlook-draft");
    check("a draft waits and nothing was sent", (await log()).filter((it) => it.what === "sent"), []);
    await app.click("Send");
    await app.sees("Email sent");
    await shot("63-outlook-sent");
    check("the email went out once, to Anna", (await log()).filter((it) => it.what === "sent").map((it) => [it.service, it.to]), [["outlook", "anna@example.com"]]);
  });

  await step("The calendar", async () => {
    await ask("What is on this week?", "Design review tomorrow");
    await sleep(800);
    await shot("64-calendar-answer");
    await ask("Add lunch with Anna", "Add this to your calendar?");
    await sleep(1200);
    await shot("65-event");
    check("no event was added yet", (await log()).filter((it) => it.what === "event added"), []);
    await app.click("Add");
    await app.until("the event", `document.body.innerText.includes("Added")`);
    await shot("66-event-added");
    const events = (await log()).filter((it) => it.what === "event added");
    check("one event, with its guest", events.map((it) => [it.subject, it.guests, it.isRepeat]), [["Lunch with Anna", ["anna@example.com"], false]]);
  });

  await step("A bot that may not use Outlook", async () => {
    await app.click("Plugins");
    await plugins();
    await app.click("Manage Outlook");
    await app.click(`js:document.querySelector('.plugin-bot input[aria-label="Potato"]')`);
    await sleep(400);
    await shot("67-outlook-withheld");
    const before = (await log()).filter((it) => it.what === "search").length;
    await ask("Check Outlook again, what does Anna want?");
    await sleep(6000);
    await shot("68-outlook-refused");
    check("it can't look any more", (await log()).filter((it) => it.what === "search").length, before);
    await app.click("Plugins");
    await plugins();
    await app.click("Manage Outlook");
    await app.click(`js:document.querySelector('.plugin-bot input[aria-label="Potato"]')`);
  });
}

async function trouble() {
  await step("What breaks says so, and Reconnect mends it", async () => {
    set({ google: "signedOut", microsoft: "signedOut", notion: "signedOut", studio: "off", laptop: "refuse", elevenlabs: "refuse" });
    await app.act({ do: "retryEnvironment", id: things.studio.id });
    await app.act({ do: "retryEnvironment", id: things.laptop.id });
    await ask("What does Anna want in Gmail?");
    await sleep(5000);
    await ask("Check Outlook, what does Anna want?");
    await sleep(6000);
    await ask("/notion find the launch plan");
    await sleep(8000);
    await app.click("Plugins");
    await plugins();
    await sleep(2000);
    await shot("70-plugins-broken");
    for (const [id, name, why] of [["gmail", "Gmail", /signed out/], ["outlook", "Outlook", /signed out/], ["notion", "Notion", /ended this sign-in/]]) check(`${name} says what’s wrong and offers Reconnect`, why.test(await card(id)) && /Reconnect/.test(await card(id)));
    await app.click("Manage T3 Code");
    await app.sees("Can’t be reached");
    await app.sees("Doesn’t accept this link");
    await shot("71-t3code-computers-broken");
    Object.assign(modes, { google: "ok", microsoft: "ok", notion: "ok", studio: "ok", laptop: "ok", elevenlabs: "ok" });
    await app.click("Try again");
    await app.until("Mac Studio", `/Mac Studio ?\\d+ ms/.test(document.body.innerText.replace(/\\s+/g, " "))`);
    await plugins();
    for (const name of ["Gmail", "Outlook"]) {
      await app.click(`Reconnect ${name}`);
      await app.until(`${name} again`, `/you@/.test(document.querySelector("#plugin-${name.toLowerCase()}").innerText)`);
    }
    await app.click("Reconnect Notion");
    await field("token", things.notionToken);
    await app.click("Connect");
    await app.sees("Notion is connected");
    await app.click("Done");
    await sleep(500);
    await shot("72-plugins-mended");
    const view = await app.view();
    check("both accounts are back without a file or an ID", [view.mail.gmail.account.is, view.mail.outlook.account.is, view.mail.outlook.access], ["connected", "connected", "write"]);
  });
}

async function after() {
  await step("After a restart", async () => {
    await app.close();
    app = await open({ exe: given.exe, folder: given.run, origin, keep: true });
    await ready();
    await app.click("Plugins");
    await plugins();
    await sleep(2500);
    await shot("80-after-restart");
    const { mail, isConnected, environments } = await app.view();
    check("everything is still connected", [isConnected, mail.gmail.account.is, mail.outlook.account.is, mail.outlook.email, environments.every((it) => it.online)], [true, "connected", "connected", "you@outlook.example", true]);
    const words = saved();
    check("no token is in a file or the log", ["google-access", "google-refresh", "microsoft-access", "microsoft-refresh", "notion-access", things.notionToken, things.elevenLabsKey, "stand-in-client-secret"].filter((it) => words.includes(it)), []);
    check("and no mail either", /canal|evil@example/.test(words), false);
  });

  await step("Disconnect", async () => {
    for (const [name, id, label] of [["Outlook", "outlook", "Disconnect"], ["Gmail", "gmail", "Disconnect"], ["ElevenLabs", "elevenlabs", "Forget key"], ["T3 Code", "t3code", "Disconnect"]]) {
      await plugins();
      await app.click(`Manage ${name}`);
      if (id === "t3code") {
        await app.click("Unlink Mac Studio");
        await app.click("Unlink");
      }
      await app.click(`${label}…`);
      await sleep(300);
      await shot(`81-${id}-disconnect`);
      await app.click(label);
      await sleep(1200);
      await shot(`82-${id}-disconnected`);
    }
    await plugins();
    await app.click("Manage Notion");
    for (const bot of ["Potato", "Chef"]) {
      await app.click(`js:[...document.querySelectorAll('[aria-label="${bot}"] button')].find((it) => it.textContent.startsWith("Disconnect"))`);
      if (bot === "Potato") await shot("81-notion-disconnect");
      await app.click("Disconnect");
      await sleep(900);
    }
    await shot("82-notion-disconnected");
    await plugins();
    await sleep(500);
    await shot("83-all-disconnected");
    const { mail, isConnected } = await app.view();
    check("every account is off", [isConnected, mail.gmail.account.is, mail.outlook.account.is], [false, "off", "off"]);
    check("Google was told", (await log()).some((it) => it.what === "revoked"));
    check("nothing is left in Credential Manager", forgetSecrets(), []);
  });
}

writeFileSync(join(given.run, "../client.json"), JSON.stringify(things.gmailClient));
process.env.GUCCIBOT_STAND_IN_FILE = join(given.run, "../client.json");
forgetSecrets();
if (given.before) {
  app = await open({ exe: given.before, folder: given.run, origin, models: given.models });
  await connectTheOldWay();
  await app.close();
  app = await open({ exe: given.exe, folder: given.run, origin, keep: true });
  await ready();
  await upgraded();
} else {
  app = await open({ exe: given.exe, folder: given.run, origin, models: given.models });
  await ready();
  if (given.ffmpeg) await app.record();
  await fresh();
  await use();
  if (given.ffmpeg) console.log("frames", await app.save(join(given.proof, "plugins.mp4"), given.ffmpeg));
  await trouble();
  await after();
}
await app.close();
forgetSecrets();
writeFileSync(join(given.proof, given.before ? "upgrade.json" : "walk.json"), JSON.stringify({ failed, results, log: await log() }, null, 1));
console.log(`\n${results.filter((it) => it.isFine).length} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
