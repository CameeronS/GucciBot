// Runs a debug build of the real app beside the installed one, and drives its page the way a user does. Each copy has its
// own folders, identifier and secrets, and `stand-in.mjs` for every service on the web, so it never reaches the user's data,
// accounts, bots or T3 Code. Two copies can run beside each other. See SKILL.md, "The real app".
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, constants, copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const isMac = process.platform === "darwin", data = isMac ? "home/Library/Application Support/GucciBot" : "roaming/GucciBot";

/** Removes what a run left in Credential Manager. Only names of a verification run are touched. On a Mac each copy has a
 * keychain in its own folder, which goes with that. */
export function forgetSecrets() {
  if (isMac) return [];
  const listed = execFileSync("cmdkey", ["/list"], { encoding: "latin1" });
  const names = [...listed.matchAll(/target=(dev\.guccibot\.verify\.\S+)/g)].map(([, name]) => name);
  for (const name of names) execFileSync("cmdkey", [`/delete:${name}`], { stdio: "ignore" });
  return names;
}

/** Copies that run at the same time each need a `name`, a `folder`, a place for the window on a Mac, and a `port` on Windows. `computer` is what a copy is
 * called on the other ones, and `relay` where typed codes are looked for. `seed` changes the first settings, and `null` leaves them out. `files` are more
 * of what the app's data folder has at the first start. On Windows
 * `models` is a folder with the speech models, copied so nothing is downloaded, and `isAlone` leaves them, the microphone and the network out. */
export async function open({ exe, folder, origin, models, name, computer, relay, port = 9417, seed = {}, files = {}, width = 1040, height = 720, x = 40, y = 60, theme = "dark", keep = false, isAlone = false }) {
  if (!keep) forget(folder);
  const put = (path, content) => {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), typeof content === "string" ? content : JSON.stringify(content));
  };
  for (const it of ["t3/caches", ...(isMac ? ["home/Library/Keychains", "home/Library/Preferences"] : ["local", "home/AppData/Local", "home/AppData/Roaming", "home/AppData/LocalLow"])]) mkdirSync(join(folder, it), { recursive: true });
  // Without a seed it's the very first start.
  if (!keep && seed) {
    put(`${data}/settings.json`, {
      bots: { bots: [{ id: "first", name: "Potato", voice: "Harper", color: 0 }, { id: "0A0B0C0D-0000-4000-8000-000000000001", name: "Chef", voice: "Harper", color: 1 }], currentId: "first" },
      shortcut: "Control+Alt+F9", speaksUp: false, showsInTray: false, keepsReady: false, direct: { runner: "claude" }, theme, ...seed,
    });
  }
  if (!keep) for (const [path, content] of Object.entries(files)) put(`${data}/${path}`, content);
  if (!keep && models) {
    cpSync(models, join(folder, `${data}/models`), { recursive: true });
  }
  const claude = join(folder, isMac ? "claude" : "claude.cmd"), none = join(folder, isMac ? "none" : "t3.cmd");
  put(isMac ? "claude" : "claude.cmd", isMac ? `#!/bin/sh\nexec "${process.execPath}" "${join(here, "stand-in-claude.mjs")}" "$@"\n` : `@"${process.execPath}" "${join(here, "stand-in-claude.mjs")}" %*`);
  put(isMac ? "none" : "t3.cmd", isMac ? "#!/bin/sh\nexit 1\n" : "@exit /b 1");
  // T3 Code is where this file says, which is the stand-in.
  put("t3/userdata/server-runtime.json", { port: Number(new URL(origin).port) });
  const env = { ...process.env, T3CODE_HOME: join(folder, "t3"), GUCCIBOT_STAND_IN: origin, GUCCIBOT_CLAUDE: claude, GUCCIBOT_T3: none, STAND_IN_CLAUDE: folder, GUCCIBOT_VERIFY_FILE: join(folder, "verify.json"),
    ...(name && { GUCCIBOT_STAND_IN_NAME: name }), ...(computer && { GUCCIBOT_STAND_IN_COMPUTER: computer }), ...(relay && { GUCCIBOT_RELAY: relay }), ...(isAlone && { GUCCIBOT_STAND_IN_ALONE: "1" }) };
  for (const name of Object.keys(env)) if (/^(CLAUDE|ANTHROPIC|T3CODE_(?!HOME))/.test(name)) delete env[name];
  rmSync(join(folder, "verify.json"), { force: true });
  const bridge = async (path, body) => {
    const { port, token } = JSON.parse(readFileSync(join(folder, "verify.json"), "utf8"));
    const answer = await fetch(`http://127.0.0.1:${port}${path}`, { method: body ? "POST" : "GET", headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, body: body && JSON.stringify(body) });
    if (!answer.ok) throw new Error(`The app answered ${answer.status} to ${path}`);
    return path === "/shot" ? Buffer.from(await answer.arrayBuffer()) : answer.json();
  };
  const copy = { exe, folder, env, port, width, height, x, y, name, bridge };
  const { app, js, at, type, press, picture, size, close, ...more } = isMac ? await onMac(copy, none) : await onWindows(copy);
  const until = async (what, expression, ms = 30_000) => {
    for (const start = Date.now(); !(await js(expression)); await sleep(80)) if (Date.now() - start > ms) throw new Error(`Never happened: ${what}`);
  };
  // What a user can click: shown, enabled, and named so by its label or words. The open dialog hides what's behind it, and so does a page.
  const find = (name) => `(() => {
    const root = [...document.querySelectorAll("dialog[open]")].at(-1) ?? document.body, wanted = ${JSON.stringify(name)};
    const named = (it) => (it.getAttribute("aria-label") ?? (it.labels?.[0] ?? it).textContent).replace(/\\s+/g, " ").trim();
    return [...root.querySelectorAll("button, input, select, a, summary, [role=switch]")].find((it) => !it.disabled && !it.closest("[inert]") && it.getClientRects().length && (named(it) === wanted || it.title === wanted));
  })()`;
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
  const says = (text) => `document.body.innerText.replace(/\\s+/g, " ").includes(${JSON.stringify(text)})`;
  return {
    app, js, until, click, type, press, sleep, says, find, size, close, picture, folder, name,
    sees: (text, ms) => until(`“${text}” on the screen`, says(text), ms),
    /** What the pages show, as JSON, and a command of a page: `command("homes")`. */
    view: () => bridge("/view"),
    act: (act) => bridge("/act", act),
    command: (name, given = {}) => bridge("/command", { name, with: given }),
    /** A code to join this copy with, and its link. */
    invite: () => bridge("/invite", {}),
    menu: () => bridge("/menu"),
    said: () => existsSync(join(folder, "said.ndjson")) ? readFileSync(join(folder, "said.ndjson"), "utf8").trim().split("\n").map((it) => JSON.parse(it)) : [],
    shot: async (file) => {
      await more.settle?.();
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, await picture());
    },
    ...more,
  };
}

/** Throws away the folder of a copy that ended, and what the system kept of it. */
export function forget(folder) {
  const bundle = join(folder, "GucciBot.app");
  if (isMac && existsSync(bundle)) {
    // Or macOS would go on opening links and pictures with an app that's gone.
    execFileSync("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister", ["-u", bundle]);
    // The place of its window is with the user's own preferences, whatever its home folder is.
    const name = execFileSync("plutil", ["-extract", "CFBundleIdentifier", "raw", join(bundle, "Contents/Info.plist")], { encoding: "utf8" }).trim();
    if (name.startsWith("dev.guccibot.verify.")) {
      spawnSync("defaults", ["delete", name], { stdio: "ignore" });
      rmSync(join(homedir(), "Library/Preferences", `${name}.plist`), { force: true });
    }
  }
  // On Windows the page lets go of its files a moment after the app ended.
  rmSync(folder, { recursive: true, force: true, maxRetries: 40, retryDelay: 250 });
}

/** An app of its own, so macOS keeps it apart from the user's. Clicks and keys go into the page and not through the system,
 * which would need the user's permission and their screen. */
async function onMac({ exe, folder, env, width, height, x, y, name = "verify", bridge }, none) {
  const home = join(folder, "home"), contents = join(folder, "GucciBot.app/Contents"), program = join(contents, "MacOS/GucciBot");
  chmodSync(env.GUCCIBOT_CLAUDE, 0o755);
  chmodSync(none, 0o755);
  mkdirSync(dirname(program), { recursive: true });
  copyFileSync(exe, program, constants.COPYFILE_FICLONE);
  copyFileSync(join(here, "../../../../rust/app/Info.plist"), join(contents, "Info.plist"));
  for (const [key, value] of Object.entries({ CFBundleIdentifier: `dev.guccibot.verify.${name}`, CFBundleName: `GucciBot ${name}`, CFBundleExecutable: "GucciBot", CFBundlePackageType: "APPL", CFBundleShortVersionString: "0.0.1" })) {
    execFileSync("plutil", ["-replace", key, "-string", value, join(contents, "Info.plist")]);
  }
  // Nothing of the user's own: another home folder, no programs of theirs, and a keychain that goes with the folder.
  Object.assign(env, { HOME: home, CFFIXED_USER_HOME: home, PATH: "/usr/bin:/bin:/usr/sbin:/sbin", SHELL: "/bin/sh", GUCCIBOT_CODEX: none });
  const keychain = join(home, "Library/Keychains/copy.keychain-db"), security = (...args) => execFileSync("security", args, { env, stdio: "pipe" });
  if (!existsSync(keychain)) {
    security("create-keychain", "-p", "verify", keychain);
    security("set-keychain-settings", keychain);
    security("list-keychains", "-d", "user", "-s", keychain);
    security("default-keychain", "-d", "user", "-s", keychain);
  }
  security("unlock-keychain", "-p", "verify", keychain);
  if (!security("default-keychain").toString().includes(keychain)) throw new Error("This copy would use the user's own keychain.");
  const app = spawn(program, [], { env, cwd: folder, stdio: "ignore" });
  const log = () => existsSync(join(folder, data, "logs/guccibot.log")) ? readFileSync(join(folder, data, "logs/guccibot.log"), "utf8").split("\n").slice(-40).join("\n") : "";
  const js = async (expression, window = "main") => {
    // What's there in the page is written out, so nothing but JSON comes back.
    const came = await bridge("/page", { window, js: `(() => { try { return { is: ${expression} } } catch (error) { return { wrong: String(error) } } })()` });
    if (came?.wrong) throw new Error(came.wrong);
    return came?.is;
  };
  for (let i = 0, isThere; !isThere; i++) {
    await sleep(250);
    if (app.exitCode != null || app.signalCode) throw new Error(`The app ended with ${app.exitCode ?? app.signalCode}.\n${log()}`);
    if (i > 240) throw new Error(`The app never showed its page.\n${log()}`);
    isThere = await js(`!!document.body?.innerText`).catch(() => false);
  }
  const at = (x, y) => js(`(() => {
    const it = document.elementFromPoint(${x}, ${y}), given = { bubbles: true, cancelable: true, composed: true, clientX: ${x}, clientY: ${y}, detail: 1 };
    it.dispatchEvent(new PointerEvent("pointerdown", given));
    if (it.dispatchEvent(new MouseEvent("mousedown", given))) it.closest("button, input, textarea, select, a, summary, [tabindex]")?.focus();
    it.dispatchEvent(new PointerEvent("pointerup", given));
    it.dispatchEvent(new MouseEvent("mouseup", given));
    it.dispatchEvent(new MouseEvent("click", given));
    return true;
  })()`);
  const type = async (text, pace = 12) => {
    for (const key of text) {
      await js(`document.execCommand("insertText", false, ${JSON.stringify(key)})`);
      await sleep(pace);
    }
  };
  const press = async (key) => {
    await js(`(() => {
      const it = document.activeElement ?? document.body, given = { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true };
      if (it.dispatchEvent(new KeyboardEvent("keydown", given)) && given.key === "Enter") it.form?.requestSubmit();
      it.dispatchEvent(new KeyboardEvent("keyup", given));
      return true;
    })()`);
    await sleep(200);
  };
  const size = (width, height) => bridge("/size", { width, height, x, y });
  await size(width, height);
  return {
    app, js, at, type, press, size, log, picture: () => bridge("/shot", {}),
    /** A smaller one as a TIFF, quick enough for a film. */
    frame: (width) => bridge("/shot", { width, raw: true }),
    /** What was still coming in is there. A window that macOS doesn't draw would show its first moment for good. */
    settle: async () => {
      await js(`document.getAnimations().forEach((it) => it.effect.getComputedTiming().endTime < Infinity && it.finish())`);
      await sleep(80);
    },
    /** Opens a link with this copy, the way the system does. */
    link: (link) => execFileSync("open", ["-g", "-a", join(folder, "GucciBot.app"), link]),
    close: async () => {
      await bridge("/quit", {}).catch(() => {});
      for (let i = 0; i < 40 && app.exitCode == null && !app.signalCode; i++) await sleep(250);
      if (app.exitCode == null && !app.signalCode) app.kill();
    },
  };
}

async function onWindows({ exe, folder, env, port, width, height, bridge }) {
  Object.assign(env, { APPDATA: join(folder, "roaming"), LOCALAPPDATA: join(folder, "local"), USERPROFILE: join(folder, "home"),
    WEBVIEW2_USER_DATA_FOLDER: join(folder, "webview"), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` });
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
    console.log(readFileSync(join(folder, data, "logs/guccibot.log"), "utf8").split("\n").slice(-40).join("\n"));
    process.exit(2);
  });
  const js = async (expression) => {
    const { result, exceptionDetails: wrong } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (wrong) throw new Error(wrong.exception?.description ?? wrong.text);
    return result.value;
  };
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
  const at = async (x, y) => {
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 });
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
  return {
    app, js, send, at, type, press,
    picture: async () => Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"),
    /** Opens a link the way the system does: it starts the app once more, and the running copy takes it. */
    link: (link) => execFileSync(exe, [link], { env, cwd: folder, stdio: "ignore" }),
    size: (width, height) => send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false }),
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
