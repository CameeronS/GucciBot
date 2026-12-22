import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { open, sentence, sleep } from "./rig.mjs";
const S = process.env.SCRATCH, P = S + "/proof/", a = await open(S + "/app-after", "after", 9412);
const out = []; let bad = 0;
const check = (name, got, want) => { let ok = true; try { assert.deepEqual(got, want); } catch { ok = false; bad++; } out.push({ ok, name, got, ...(!ok && { want }) }); console.log(ok ? "PASS" : "FAIL", name, JSON.stringify(got), ok ? "" : "WANT " + JSON.stringify(want)); };
const pick = async () => { const s = await a.state(); return { text: s.text, caret: s.caret[0], menu: s.menu, chips: s.chips }; };
const menu = () => a.until("menu", `!!document.querySelector('#skills [aria-selected="true"]')`, 4000);
const lastSent = async (n) => { await a.until("sent", `${a.F}.value === ""`, 8000); for (let i = 0; i < 80 && a.said().length < n; i++) await sleep(100); return a.said().at(-1); };
const blocks = (m) => ["RELEASE-CHECK", "SHIP-RELEASE", "REVIEW-PRS", "LINT-FIX"].filter((b) => m.includes("BODY-" + b));
try {
  await a.until("composer", `!!${a.F} && !document.querySelector(".opening")`);
  await a.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 640, deviceScaleFactor: 2, mobile: false });
  await sleep(4000); await a.clear();

  // The sentence in the screenshot.
  await a.record(); await sleep(400);
  await a.type(sentence, 35); await menu(); await sleep(900);
  check("the exact sentence opens the menu", (await a.state()).rows, ["/release-check", "/review-prs", "/ship-release", "/lint-fix"]);
  await a.shot(P + "after-menu.png");
  await a.key("ArrowDown"); await sleep(350); await a.key("ArrowDown"); await sleep(350); await a.key("ArrowUp"); await sleep(350);
  await a.type("ship", 140); await sleep(700);
  check("it filters as the user types", (await a.state()).rows, ["/ship-release"]);
  await a.shot(P + "after-filter.png");
  await a.key("Tab"); await sleep(700);
  const picked = sentence + "ship-release ";
  check("Tab puts the chip there, caret right after", await pick(), { text: picked, caret: picked.length, menu: false, chips: ["/ship-release"] });
  await a.type("after ", 60); await a.type("/", 60); await menu(); await sleep(600); await a.type("rel", 140); await sleep(500); await a.key("Enter"); await sleep(500);
  await a.type("passes", 60); await sleep(900);
  const full = picked + "after /release-check passes";
  check("a second chip, picked with Enter, nothing sent yet", { ...(await pick()), sent: a.said().filter((m) => m.includes('shipper')).length }, { text: full, caret: full.length, menu: false, chips: ["/ship-release", "/release-check"], sent: 0 });
  await a.shot(P + "after-chips.png");
  await a.key("Enter");
  const got = await lastSent(2); // The first is the app's briefing of a new bot.
  await sleep(1200); await a.shot(P + "after-sent.png");
  console.log("frames", await a.save(P + "after"));
  check("the bot gets the sentence as typed", got.trimStart().startsWith(full + "\n\n[Typed message]"), true);
  check("with both skills, told not to just run them", [blocks(got), got.includes("Follow it now"), got.includes("each where its /name stands")], [["RELEASE-CHECK", "SHIP-RELEASE"], false, true]);
  check("the chat shows it as typed", (await a.js(`[...document.querySelectorAll(".mine")].at(-1).innerText`)).includes(full), true);
  writeFileSync(P + "sent-to-bot.txt", got);
  await sleep(1500);

  // Words that only look like it.
  for (const text of ["see a/b", "open https://x.com/y", "look in /usr/bin", "read file.txt/other", "by 1/2", "and/or", "~/notes", "C:/work", "1 / 2 is a half"]) {
    await a.clear(); await a.type(text); await sleep(250);
    const s = await a.state(); check(`no menu or chip: ${text}`, [s.text, s.menu, s.chips], [text, false, []]);
  }
  let sent = a.said().length;
  await a.clear(); await a.type("Compare https://x.com/lint-fix with /usr/bin and a/lint-fix on 1/2"); await a.key("Enter");
  const plain = await lastSent(sent + 1);
  check("paths and links are sent as they are, with no skill", [plain.startsWith("Compare https://x.com/lint-fix with /usr/bin and a/lint-fix on 1/2"), blocks(plain)], [true, []]);
  await sleep(1500);

  // The start, as before.
  await a.clear(); await a.type("/"); await menu(); await a.type("lint"); await sleep(200); await a.key("Tab"); await a.type("now"); await sleep(400);
  check("a slash at the very start", await pick(), { text: "/lint-fix now", caret: 13, menu: false, chips: ["Lint Fix"] });
  await a.shot(P + "after-leading.png");
  sent = a.said().length; await a.key("Enter"); const lead = await lastSent(sent + 1);
  check("which the bot is told to run", [blocks(lead), lead.includes("Follow it now, yourself, here")], [["LINT-FIX"], true]);
  await sleep(1500);

  // In the middle, over lines, with the mouse.
  await a.clear(); await a.type("First line\nrun , then stop\nlast line");
  await a.key("ArrowUp"); await a.key("Home"); for (let i = 0; i < 4; i++) await a.key("ArrowRight");
  await a.type("/"); await menu(); await a.type("rev"); await sleep(300); await a.click("#skills [role=option]"); await sleep(300);
  check("on the second line, before a comma, by mouse", await pick(), { text: "First line\nrun /review-prs, then stop\nlast line", caret: 26, menu: false, chips: ["/review-prs"] });
  await a.shot(P + "after-multiline.png");
  await a.key("z", 2); await sleep(300); const undone = (await a.state()).text;
  await a.key("y", 2); await sleep(300);
  check("one Undo, one Redo", [undone, (await a.state()).text], ["First line\nrun /rev, then stop\nlast line", "First line\nrun /review-prs, then stop\nlast line"]);
  await a.clear(); await a.type("run tests"); await a.key("Home"); for (let i = 0; i < 4; i++) await a.key("ArrowRight");
  await a.type("/"); await menu(); await a.key("Tab"); await sleep(200);
  check("right before a word, which stays", await pick(), { text: "run /review-prs tests", caret: 16, menu: false, chips: ["/review-prs"] } /* the most recent one is first */);

  // Selection replace.
  await a.clear(); await a.type("please run THIS now"); await a.js(`${a.F}.setSelectionRange(11, 15)`); await a.type("/"); await menu(); await a.type("ship"); await sleep(200); await a.key("Enter"); await sleep(200);
  check("over a selection", await pick(), { text: "please run /ship-release now", caret: 25, menu: false, chips: ["/ship-release"] });

  // Escape, and paste.
  await a.clear(); await a.type("go to /"); await menu(); await a.key("Escape"); await sleep(150); const closed = (await a.state()).menu; await a.type("l"); await sleep(300);
  check("Escape closes it and typing on leaves it closed", [closed, (await a.state()).menu, (await a.state()).text], [false, false, "go to /l"]);
  const paste = async (text) => { await a.js(`(() => { const t = document.createElement("textarea"); document.body.append(t); t.value = ${JSON.stringify(text)}; t.select(); document.execCommand("cut"); t.remove(); ${a.F}.focus(); })()`); await a.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "v", code: "KeyV", windowsVirtualKeyCode: 86, modifiers: 2, commands: ["paste"] }); await a.send("Input.dispatchKeyEvent", { type: "keyUp", key: "v", code: "KeyV", windowsVirtualKeyCode: 86, modifiers: 2 }); await sleep(400); };
  await a.clear(); await paste("then look at /li"); let s = await a.state();
  check("paste opens nothing", [s.text, s.menu], ["then look at /li", false]);
  await a.clear(); await paste("run /lint-fix and /ship-release"); s = await a.state();
  check("pasted commands get their chips", [s.menu, s.chips], [false, ["/lint-fix", "/ship-release"]]);

  // Composition, as an input method does it.
  await a.clear(); await a.type("run ");
  await a.send("Input.imeSetComposition", { text: "/", selectionStart: 1, selectionEnd: 1 }); await sleep(100);
  await a.send("Input.imeSetComposition", { text: "/s", selectionStart: 2, selectionEnd: 2 }); await sleep(300);
  await a.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Process", code: "Enter", windowsVirtualKeyCode: 229 }); await sleep(200);
  const during = (await a.state()).text;
  await a.send("Input.insertText", { text: "/ship" }); await menu(); await a.key("Tab"); await sleep(200);
  check("composition isn't cut short, and picking works after it", [during, (await pick()).text], ["run /s", "run /ship-release "]);
  await a.clear(); await a.type("こんにちは /"); await menu(); await a.type("lint"); await sleep(200); await a.key("Tab"); await sleep(200);
  check("after Japanese text", (await pick()).text, "こんにちは /lint-fix ");

  // The mirror drawn over the field wraps as the field does, chips or not.
  const long = "Please run /release-check and then /review-prs before you even think about /ship-release because the last time we skipped /release-check it went badly and /lint-fix was red too";
  const layout = () => a.js(`(() => { const m = document.querySelector(".mirror"), out = []; const w = document.createTreeWalker(m, NodeFilter.SHOW_TEXT); let n; while ((n = w.nextNode())) for (let i = 0; i < n.length; i++) { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + 1); const b = r.getBoundingClientRect(); out.push([Math.round(b.x * 4) / 4, Math.round(b.y)]); } return out; })()`);
  for (const width of [1000, 620]) {
    await a.send("Emulation.setDeviceMetricsOverride", { width, height: 640, deviceScaleFactor: 2, mobile: false });
    await a.clear(); await paste(long); await sleep(500);
    const plain = await a.js(`(() => { const f = ${a.F}, d = document.createElement("div"), s = getComputedStyle(f), b = f.getBoundingClientRect(); for (const k of ["font", "letterSpacing", "lineHeight", "textRendering", "fontKerning"]) d.style[k] = s[k]; Object.assign(d.style, { position: "fixed", left: b.left + "px", top: b.top + "px", width: f.clientWidth + "px", whiteSpace: "pre-wrap", overflowWrap: "break-word" }); d.textContent = f.value; document.body.append(d); const out = []; for (let i = 0; i < f.value.length; i++) { const r = document.createRange(); r.setStart(d.firstChild, i); r.setEnd(d.firstChild, i + 1); const c = r.getBoundingClientRect(); out.push([c.x, c.y]); } d.remove(); return out; })()`);
    const now = await layout(), chips = (await a.state()).chips.length;
    const off = Math.max(...now.map(([x, y], i) => Math.abs(x - plain[i][0]) + (Math.abs(y - plain[i][1]) > 3 ? 100 : 0)));
    check(`${width}px wide: every character under its caret position`, [now.length === long.length, chips, off < 1], [true, 5, true]); console.log("worst offset px", off, "field kerning", await a.js(`getComputedStyle(${a.F}).fontKerning`));
    await a.shot(P + `after-wrap-${width}.png`);
  }
  check("no page errors", (await a.native("/view")).problem ?? null, null);
} catch (e) { bad++; console.log(e); await a.shot(P + "after-fail.png").catch(() => {}); }
writeFileSync(P + "native-checks.json", JSON.stringify(out, null, 1));
await a.close(); console.log(bad ? `${bad} FAILED` : `all ${out.length} passed`); process.exit(bad ? 1 : 0);
