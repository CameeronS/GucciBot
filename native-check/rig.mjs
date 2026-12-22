// Runs a build of the real app with its own identity, home, app data and a stand-in `claude`, and drives its page over CDP.
import { spawn, execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync, readFileSync, existsSync, rmSync, cpSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
const S = process.env.SCRATCH;
const require = createRequire(join(S, "ff/x.js")), WebSocket = require("ws"), ffmpeg = require("ffmpeg-static");
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const sentence = "I want you to create a bot called shipper inside the GucciBot team, his primary task is to run /";
export async function open(build, name, port, { theme = "dark" } = {}) {
  const dir = join(S, "runs", name);
  rmSync(dir, { recursive: true, force: true });
  const put = (p, t) => { mkdirSync(join(dir, p, ".."), { recursive: true }); writeFileSync(join(dir, p), typeof t === "string" ? t : JSON.stringify(t)); };
  const bot = (id, name, color, tag) => ({ id, name, voice: "Harper", color, tag });
  const mine = (body) => ({ owner: "first", body });
  put("roaming/GucciBot/settings.json", {
    bots: { bots: [bot("first", "Dr. Eggbot", 0, "Engineer"), bot("w", "Waffle", 1, "Research")], currentId: "first" },
    theme, shortcut: "Control+Alt+F9", speaksUp: false, showsInTray: false, direct: { runner: "claude" },
    skills: { saved: {
      "release-check": mine("---\ndescription: Verify the release checklist before tagging.\n---\nCheck the changelog, the version and CI. BODY-RELEASE-CHECK"),
      "ship-release": mine("---\ndescription: Tag, build and publish a new version.\n---\nTag the commit and publish. BODY-SHIP-RELEASE"),
      "review-prs": mine("---\ndescription: Review every open pull request and leave comments.\n---\nRead each diff. BODY-REVIEW-PRS"),
    }, access: {} },
  });
  put("home/.claude/skills/lint-fix/SKILL.md", "---\ndescription: Run the formatter and fix lint errors.\n---\nRun the linter. BODY-LINT-FIX");
  put("claude.cmd", `@"${process.execPath}" "${join(S, "rig/claude.mjs")}" %*`);
  for (const d of ["local", "t3/caches", "tmp", "home/AppData/Local", "home/AppData/Roaming", "home/AppData/LocalLow"]) mkdirSync(join(dir, d), { recursive: true });
  cpSync(join(process.env.REAL_MODELS), join(dir, "roaming/GucciBot/models"), { recursive: true });
  const env = { ...process.env, APPDATA: join(dir, "roaming"), LOCALAPPDATA: join(dir, "local"), ...(process.env.REAL_HOME ? {} : { USERPROFILE: join(dir, "home") }),
    T3CODE_HOME: join(dir, "t3"), GUCCIBOT_CLAUDE: join(dir, "claude.cmd"), RIG: dir, GUCCIBOT_VERIFY_FILE: join(dir, "verify.json"),
    RIG_HELLO: process.env.RIG_HELLO, WEBVIEW2_USER_DATA_FOLDER: join(dir, "webview"), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` };
  for (const k of Object.keys(env)) if (/^(CLAUDE|ANTHROPIC|T3CODE_(?!HOME))/.test(k)) delete env[k];
  const app = spawn(join(build, "guccibot.exe"), [], { env, cwd: dir, stdio: "ignore" });
  let page, urls = [];
  for (let i = 0; i < 120 && !page; i++) {
    await sleep(500);
    if (app.exitCode != null) throw new Error("app exited " + app.exitCode);
    page = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).then((l) => l.find((t) => (urls = [...new Set([...urls, t.url])], t.type === "page" && !/bar/.test(t.url) && /localhost/.test(t.url))), () => null);
  }
  if (!page) app.kill();
  if (!page) throw new Error("no page " + urls);
  const ws = new WebSocket(page.webSocketDebuggerUrl, { perMessageDeflate: false });
  await new Promise((r) => ws.on("open", r));
  let id = 0; const waiting = new Map(), frames = [];
  ws.on("message", (d) => {
    const m = JSON.parse(d);
    if (m.id) { const [ok, no] = waiting.get(m.id); waiting.delete(m.id); m.error ? no(new Error(m.error.message)) : ok(m.result); }
    else if (m.method === "Page.screencastFrame") { frames.push([m.params.metadata.timestamp, m.params.data]); send("Page.screencastFrameAck", { sessionId: m.params.sessionId }); }
  });
  const send = (method, params = {}) => new Promise((ok, no) => { waiting.set(++id, [ok, no]); ws.send(JSON.stringify({ id, method, params })); });
  const js = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description);
    return r.result.value;
  };
  await send("Page.enable");
  const until = async (what, expression, ms = 60000) => { const t = Date.now(); while (!(await js(expression))) { if (Date.now() - t > ms) throw new Error("never: " + what); await sleep(100); } };
  const codes = { Enter: 13, Tab: 9, Escape: 27, ArrowUp: 38, ArrowDown: 40, ArrowLeft: 37, ArrowRight: 39, Backspace: 8, Home: 36, End: 35 };
  const key = async (key, modifiers = 0, code = key) => {
    const it = { key, code: codes[key] ? key : "Key" + key.toUpperCase(), windowsVirtualKeyCode: codes[key] ?? key.toUpperCase().charCodeAt(0), modifiers };
    if (key === "Enter" && modifiers !== 2) it.text = "\r";
    await send("Input.dispatchKeyEvent", { type: it.text ? "keyDown" : "rawKeyDown", ...it });
    await send("Input.dispatchKeyEvent", { type: "keyUp", ...it, text: undefined }); await sleep(60);
  };
  const type = async (text, pace = 15) => { for (const c of text) {
    if (c === "\n") await key("Enter", 8);
    else { await send("Input.dispatchKeyEvent", { type: "keyDown", key: c, text: c }); await send("Input.dispatchKeyEvent", { type: "keyUp", key: c }); }
    await sleep(pace);
  } };
  const F = `document.querySelector('main textarea[aria-label="Message"]')`;
  const state = () => js(`(() => { const f = ${F}; return { text: f.value, caret: [f.selectionStart, f.selectionEnd], menu: !!document.querySelector("#skills"),
    rows: [...document.querySelectorAll("#skills [role=option] strong")].map((e) => e.textContent), empty: document.querySelector("#skills [role=status]")?.textContent ?? null,
    chips: [...document.querySelectorAll(".mirror .skill-chip, .mirror .skill-token")].map((e) => e.textContent.trim()) }; })()`);
  const click = async (selector) => { const b = await js(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`); return at(...b); };
  const at = async (x, y) => { for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 }); await sleep(80); };
  const clear = async () => { await js(`${F}.focus()`); await key("a", 2); await key("Backspace"); await sleep(80); };
  const shot = async (file) => writeFileSync(file, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  const record = () => { frames.length = 0; return send("Page.startScreencast", { format: "png", everyNthFrame: 1 }); };
  const save = async (file) => {
    await sleep(600); await send("Page.stopScreencast");
    const d = join(dir, "frames"); rmSync(d, { recursive: true, force: true }); mkdirSync(d);
    const end = Date.now() / 1000; let list = "";
    frames.forEach(([t, data], i) => { writeFileSync(join(d, `${i}.png`), Buffer.from(data, "base64"));
      list += `file '${i}.png'\nduration ${Math.max(0.01, (frames[i + 1]?.[0] ?? Math.max(end, t + 1)) - t).toFixed(3)}\n`; });
    writeFileSync(join(d, "list.txt"), list + `file '${frames.length - 1}.png'\n`);
    const run = (...a) => execFileSync(ffmpeg, ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", join(d, "list.txt"), ...a]);
    run("-vf", "fps=30,scale=trunc(iw/2)*2:trunc(ih/2)*2", "-pix_fmt", "yuv420p", "-crf", "18", file + ".mp4");
    execFileSync(ffmpeg, ["-y", "-loglevel", "error", "-i", file + ".mp4", "-vf", "fps=12,tpad=stop_mode=clone:stop_duration=1,scale='min(1100,iw)':-2:flags=lanczos,split[a][b];[a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=none", file + ".gif"]);
    return frames.length;
  };
  const said = () => existsSync(join(dir, "claude.said")) ? readFileSync(join(dir, "claude.said"), "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((m) => m.type === "user").map((m) => typeof m.message.content === "string" ? m.message.content : m.message.content.map((c) => c.text ?? "").join("")) : [];
  const native = async (path, body) => { const v = JSON.parse(readFileSync(join(dir, "verify.json"))); return fetch(`http://127.0.0.1:${v.port}${path}`, { method: body ? "POST" : "GET", headers: { authorization: `Bearer ${v.token}`, "content-type": "application/json" }, body: body && JSON.stringify(body) }).then((r) => r.json()); };
  const close = async () => { await native("/quit", {}).catch(() => {}); await sleep(1500); if (app.exitCode == null) app.kill(); ws.terminate(); };
  return { dir, app, js, send, until, key, type, state, click, at, clear, shot, record, save, said, native, close, F };
}
