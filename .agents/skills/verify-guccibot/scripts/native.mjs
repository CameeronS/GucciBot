// Runs a debug build of the real app on Windows beside the installed one, and drives its page the way a user does.
// The copy has its own folders and single-instance name, `stand-in.mjs` for every service on the web, and its own names in
// Credential Manager, so it never reaches the user's data, accounts, bots or T3 Code. See SKILL.md, "The real app on Windows".
import { execFileSync, spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** Removes what a run left in Credential Manager. Only names of a verification run are touched. */
export function forgetSecrets() {
  const listed = execFileSync("cmdkey", ["/list"], { encoding: "latin1" });
  const names = [...listed.matchAll(/target=(dev\.guccibot\.verify\.\S+)/g)].map(([, name]) => name);
  for (const name of names) execFileSync("cmdkey", [`/delete:${name}`], { stdio: "ignore" });
  return names;
}

/** `models` is a folder with the speech models, copied so nothing is downloaded. `seed` changes the first settings. */
export async function open({ exe, folder, origin, models, port = 9417, seed = {}, width = 1040, height = 720, theme = "dark", keep = false }) {
  if (!keep) rmSync(folder, { recursive: true, force: true });
  const put = (path, content) => {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), typeof content === "string" ? content : JSON.stringify(content));
  };
  for (const it of ["local", "t3/caches", "home/AppData/Local", "home/AppData/Roaming", "home/AppData/LocalLow"]) mkdirSync(join(folder, it), { recursive: true });
  if (!keep) {
    put("roaming/GucciBot/settings.json", {
      bots: { bots: [{ id: "first", name: "Potato", voice: "Harper", color: 0 }, { id: "0A0B0C0D-0000-4000-8000-000000000001", name: "Chef", voice: "Harper", color: 1 }], currentId: "first" },
      shortcut: "Control+Alt+F9", speaksUp: false, showsInTray: false, keepsReady: false, direct: { runner: "claude" }, theme, ...seed,
    });
    cpSync(models, join(folder, "roaming/GucciBot/models"), { recursive: true });
  }
  put("claude.cmd", `@"${process.execPath}" "${join(here, "stand-in-claude.mjs")}" %*`);
  put("t3.cmd", "@exit /b 1");
  // T3 Code is where this file says, which is the stand-in.
  put("t3/userdata/server-runtime.json", { port: Number(new URL(origin).port) });
  const env = { ...process.env, APPDATA: join(folder, "roaming"), LOCALAPPDATA: join(folder, "local"), USERPROFILE: join(folder, "home"), T3CODE_HOME: join(folder, "t3"),
    GUCCIBOT_STAND_IN: origin, GUCCIBOT_CLAUDE: join(folder, "claude.cmd"), GUCCIBOT_T3: join(folder, "t3.cmd"), STAND_IN_CLAUDE: folder, GUCCIBOT_VERIFY_FILE: join(folder, "verify.json"),
    WEBVIEW2_USER_DATA_FOLDER: join(folder, "webview"), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` };
  for (const name of Object.keys(env)) if (/^(CLAUDE|ANTHROPIC|T3CODE_(?!HOME))/.test(name)) delete env[name];
  rmSync(join(folder, "verify.json"), { force: true });
  const app = spawn(exe, [], { env, cwd: folder, stdio: "ignore" });

  let page;
  for (let i = 0; i < 180 && !page; i++) {
    await sleep(500);
    if (app.exitCode != null) throw new Error(`The app exited with ${app.exitCode}.`);
    const pages = await fetch(`http://127.0.0.1:${port}/json`).then((it) => it.json()).catch(() => []);
    page = pages.find(({ type, url }) => type === "page" && /localhost/.test(url) && !/bar/.test(url));
  }
  if (!page) {
    app.kill();
    throw new Error("The app never showed its page.");
  }
  const socket = new WebSocket(page.webSocketDebuggerUrl), waiting = new Map(), frames = [];
  await new Promise((done) => socket.addEventListener("open", done));
  let last = 0;
  const send = (method, params = {}) => new Promise((done, fail) => {
    waiting.set(++last, { done, fail });
    socket.send(JSON.stringify({ id: last, method, params }));
  });
  socket.addEventListener("message", ({ data }) => {
    const said = JSON.parse(data);
    if (said.id) {
      const { done, fail } = waiting.get(said.id);
      waiting.delete(said.id);
      said.error ? fail(new Error(said.error.message)) : done(said.result);
    } else if (said.method === "Page.screencastFrame") {
      frames.push([said.params.metadata.timestamp, said.params.data]);
      send("Page.screencastFrameAck", { sessionId: said.params.sessionId });
    }
  });
  let isClosing = false;
  // Nothing would ever answer any more, and node would end without a word.
  socket.addEventListener("close", () => {
    if (isClosing) return;
    console.log(`The app's page went away. The app ${app.exitCode == null && !app.signalCode ? "still runs" : `ended with ${app.exitCode ?? app.signalCode}`}. Its log:`);
    console.log(readFileSync(join(folder, "roaming/GucciBot/logs/guccibot.log"), "utf8").split("\n").slice(-40).join("\n"));
    process.exit(2);
  });
  const js = async (expression) => {
    const { result, exceptionDetails: wrong } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (wrong) throw new Error(wrong.exception?.description ?? wrong.text);
    return result.value;
  };
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
  const until = async (what, expression, ms = 30_000) => {
    for (const start = Date.now(); !(await js(expression)); await sleep(80)) if (Date.now() - start > ms) throw new Error(`Never happened: ${what}`);
  };
  // What a user can click: shown, enabled, and named so by its label or words. The open dialog hides what's behind it.
  const find = (name) => `(() => {
    const root = [...document.querySelectorAll("dialog[open]")].at(-1) ?? document.body, wanted = ${JSON.stringify(name)};
    const named = (it) => (it.getAttribute("aria-label") ?? (it.labels?.[0] ?? it).textContent).replace(/\\s+/g, " ").trim();
    return [...root.querySelectorAll("button, input, select, a, summary, [role=switch]")].find((it) => !it.disabled && it.getClientRects().length && (named(it) === wanted || it.title === wanted));
  })()`;
  const at = async (x, y) => {
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 });
  };
  /** Clicks an element, given by name or as an expression in \`js:\`. */
  const click = async (name) => {
    const element = name.startsWith("js:") ? name.slice(3) : find(name);
    let place;
    // The page can draw it anew between two looks, so all of it happens in one.
    await until(`“${name}” to click`, `!!${element}`);
    for (const start = Date.now(); !place && Date.now() - start < 5000; await sleep(120)) {
      place = await js(`(() => {
        const it = ${element};
        if (!it) return null;
        it.scrollIntoView({ block: "nearest", behavior: "instant" });
        const seen = it.getClientRects().length && getComputedStyle(it).opacity !== "0" ? it : it.closest("label") ?? it;
        const box = seen.getBoundingClientRect(), x = box.x + box.width / 2, y = box.y + box.height / 2, top = document.elementFromPoint(x, y);
        return [x, y, !!top && (seen.contains(top) || top.contains(seen))];
      })()`);
    }
    if (!place) throw new Error(`“${name}” went away.`);
    const [x, y, isOnTop] = place;
    if (!isOnTop) throw new Error(`Something covers “${name}”.`);
    await at(x, y);
    await sleep(250);
  };
  const type = async (text, pace = 12) => {
    for (const key of text) {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key, text: key });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key });
      await sleep(pace);
    }
  };
  const press = async (key, code) => {
    const it = { key, code: key, windowsVirtualKeyCode: code, ...(key === "Enter" && { text: "\r" }) };
    await send("Input.dispatchKeyEvent", { type: it.text ? "keyDown" : "rawKeyDown", ...it });
    await send("Input.dispatchKeyEvent", { type: "keyUp", ...it, text: undefined });
    await sleep(200);
  };
  const says = (text) => `document.body.innerText.replace(/\\s+/g, " ").includes(${JSON.stringify(text)})`;
  const bridge = async (path, body) => {
    const { port, token } = JSON.parse(readFileSync(join(folder, "verify.json"), "utf8"));
    const answer = await fetch(`http://127.0.0.1:${port}${path}`, { method: body ? "POST" : "GET", headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, body: body && JSON.stringify(body) });
    return answer.json();
  };
  return {
    app, js, send, until, click, type, press, sleep, says, find,
    sees: (text, ms) => until(`“${text}” on the screen`, says(text), ms),
    view: () => bridge("/view"),
    act: (act) => bridge("/act", act),
    said: () => existsSync(join(folder, "said.ndjson")) ? readFileSync(join(folder, "said.ndjson"), "utf8").trim().split("\n").map((it) => JSON.parse(it)) : [],
    size: (width, height) => send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false }),
    shot: async (file) => {
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    },
    record: () => (frames.length = 0, send("Page.startScreencast", { format: "jpeg", quality: 90, everyNthFrame: 4 })),
    /** Makes a video of the frames so far, with ffmpeg. */
    save: async (file, ffmpeg) => {
      await sleep(600);
      await send("Page.stopScreencast");
      const place = join(folder, "frames");
      mkdirSync(place, { recursive: true });
      let list = "";
      frames.forEach(([time, data], i) => {
        writeFileSync(join(place, `${i}.jpg`), Buffer.from(data, "base64"));
        // Long waits are cut to two seconds, so the video stays watchable.
        list += `file '${i}.jpg'\nduration ${Math.min(2, Math.max(0.01, (frames[i + 1]?.[0] ?? time + 1.5) - time)).toFixed(3)}\n`;
      });
      writeFileSync(join(place, "list.txt"), `${list}file '${frames.length - 1}.jpg'\n`);
      mkdirSync(dirname(file), { recursive: true });
      execFileSync(ffmpeg, ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", join(place, "list.txt"), "-vf", "fps=30,scale=trunc(iw/2)*2:trunc(ih/2)*2", "-pix_fmt", "yuv420p", "-preset", "veryfast", "-crf", "24", file]);
      rmSync(place, { recursive: true });
      return frames.length;
    },
    close: async () => {
      isClosing = true;
      await bridge("/quit", {}).catch(() => {});
      for (let i = 0; i < 20 && app.exitCode == null; i++) await sleep(250);
      if (app.exitCode == null) app.kill();
      socket.close();
    },
  };
}
