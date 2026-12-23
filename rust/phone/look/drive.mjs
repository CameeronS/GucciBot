// Drives the phone app the way its user would, against a real home with made-up bots, and takes pictures of it:
//
//   node look/drive.mjs PICTURES        (in rust/phone, after `cargo build -p guccibot-phone --bins --examples`)
//
// It's the same app as on a phone, as a narrow window that nobody sees. What only a phone has, such as the camera and its
// photos, is made up here and said so below. Needs Xvfb, WebKitWebDriver (or its path in WEBDRIVER) and `npm ci` in relay/.
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const pictures = resolve(process.argv[2] ?? "pictures"), scratch = mkdtempSync(join(tmpdir(), "guccibot-phone-"));
const built = process.env.CARGO_TARGET_DIR ?? here("../../target");
mkdirSync(pictures, { recursive: true });

// MARK: What runs beside it

const children = new Set();
/** Its lines come in as they're printed, and `said` waits for one. */
function run(command, args, { env = {}, cwd, stdio = ["pipe", "pipe", "inherit"] } = {}) {
  const child = spawn(command, args, { env: { ...process.env, ...env }, cwd, stdio }), lines = [];
  children.add(child);
  child.on("exit", () => children.delete(child));
  child.on("error", (error) => fail(`${command}: ${error.message}`));
  if (child.stdout) createInterface(child.stdout).on("line", (line) => lines.push(line));
  const said = (what, from = 0) => until(() => lines.slice(from).find((line) => what.test(line)), `${command} to say ${what}`);
  return { child, lines, said, tell: (word) => child.stdin.write(`${word}\n`), end: () => new Promise((then) => {
    if (child.exitCode !== null || child.signalCode) return then();
    child.on("exit", then);
    child.stdin?.end();
    setTimeout(() => child.kill(), 1500).unref();
  }) };
}
const pause = (ms) => new Promise((then) => setTimeout(then, ms));
async function until(find, what, longest = 15_000) {
  for (const end = Date.now() + longest; Date.now() < end; await pause(60)) {
    const found = await find();
    if (found) return found;
  }
  throw new Error(`waited in vain for ${what}`);
}
const freePort = () => new Promise((then) => {
  const server = createServer().listen(0, "127.0.0.1", () => {
    const { port } = server.address();
    server.close(() => then(port));
  });
});
function fail(why) {
  console.error(why);
  process.exitCode = 1;
}

// MARK: The app

let session, webdriver;
async function ask(method, path, body) {
  const answer = await fetch(`http://127.0.0.1:${webdriver}${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
  const { value } = await answer.json();
  if (value?.error) throw new Error(`${value.error}: ${value.message}`);
  return value;
}
const app = {
  start: async () => {
    const options = { "webkitgtk:browserOptions": { binary: join(built, "debug/guccibot-phone"), args: [] } };
    session = `/session/${(await ask("POST", "/session", { capabilities: { alwaysMatch: options } })).sessionId}`;
    await until(() => js("return document.querySelector('.window') && !!window.guccibotPhone?.back"), "the page");
  },
  stop: () => ask("DELETE", session),
};
const js = (script, ...args) => ask("POST", `${session}/execute/sync`, { script, args });
const find = async (css) => Object.values(await ask("POST", `${session}/element`, { using: "css selector", value: css }))[0];
const isShown = (css) => js("return [...document.querySelectorAll(arguments[0])].some((it) => it.checkVisibility({ visibilityProperty: true }))", css);
const shown = (css, longest) => until(() => isShown(css), css, longest);
const gone = (css, longest) => until(async () => !await isShown(css), `${css} to go`, longest);
const text = (words, longest) => until(() => js("return document.body.innerText.includes(arguments[0])", words), `“${words}”`, longest);
const click = async (css) => {
  await shown(css);
  await ask("POST", `${session}/element/${await find(css)}/click`, {});
};
/** A button by what it says. */
const press = async (words) => {
  const mark = "it.checkVisibility() && (it.innerText.trim() === arguments[0] || it.ariaLabel === arguments[0])";
  await until(() => js(`const it = [...document.querySelectorAll("button")].filter((it) => ${mark}).at(-1);
    document.querySelector("[data-press]")?.removeAttribute("data-press"); it?.setAttribute("data-press", ""); return !!it`, words), `a button “${words}”`);
  await click("[data-press]");
};
const type = async (css, words) => ask("POST", `${session}/element/${await find(css)}/value`, { text: words });
async function picture(name) {
  await pause(450);
  writeFileSync(join(pictures, `${name}.png`), Buffer.from(await ask("GET", `${session}/screenshot`), "base64"));
}
let step = 0;
const done = (what) => console.log(`${String(++step).padStart(2)}. ${what}`);
const check = (is, what) => {
  if (!is) throw new Error(`not so: ${what}`);
};

/** A PNG that can't be made smaller without drawing it again. */
function noise(width, height) {
  const row = width * 3 + 1, data = randomBytes(row * height);
  for (let y = 0; y < height; y++) data[y * row] = 0;
  const table = Int32Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n; });
  const part = (kind, body) => {
    const all = Buffer.concat([Buffer.from(kind), body]), size = Buffer.alloc(4), sum = Buffer.alloc(4);
    size.writeUInt32BE(body.length);
    sum.writeInt32BE(~all.reduce((sum, it) => table[(sum ^ it) & 255] ^ (sum >>> 8), -1));
    return Buffer.concat([size, all, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), part("IHDR", head), part("IDAT", deflateSync(data, { level: 1 })), part("IEND", Buffer.alloc(0))]);
}

/** The system's own choice of files can't be seen here, so the driver answers it in its place. */
const givePicture = async (...paths) => {
  await js("HTMLInputElement.prototype.click = function () {}");
  await press("Photo library");
  await until(() => js("return !!document.querySelector('input[type=file]')"), "the choice of files");
  await js("document.querySelector('input[type=file]').hidden = false");
  await type("input[type=file]", paths.join("\n"));
  await js("document.querySelector('input[type=file]').hidden = true");
};

async function drive() {
  const screen = run("Xvfb", ["-displayfd", "3", "-screen", "0", "800x1000x24", "-nolisten", "tcp"], { stdio: ["pipe", "ignore", "ignore", "pipe"] });
  const display = await new Promise((then) => screen.child.stdio[3].once("data", (it) => then(`:${String(it).trim()}`)));
  // It writes down where it ran, so that goes with the rest.
  const relay = run("node", [here("../../../relay/test/serve.mjs"), "{}"], { cwd: scratch }), address = await relay.said(/^http/);
  const env = { GUCCIBOT_RELAY: address };
  const port = await freePort(), startHome = async () => {
    const home = run(join(built, "debug/examples/home"), [join(scratch, "home"), String(port)], { env });
    await home.said(/^ready/);
    return home;
  };
  let home = await startHome();
  const invite = async () => {
    const from = home.lines.length;
    home.tell("invite");
    const [, code, link] = (await home.said(/^invite /, from)).split(" ");
    return { code, link };
  };
  webdriver = await freePort();
  run(process.env.WEBDRIVER ?? "WebKitWebDriver", [`--port=${webdriver}`], { stdio: ["pipe", "ignore", "inherit"], env: {
    ...env, DISPLAY: display, WAYLAND_DISPLAY: "", GDK_BACKEND: "x11", LIBGL_ALWAYS_SOFTWARE: "1", XDG_DATA_HOME: join(scratch, "phone"),
    TAURI_AUTOMATION: "true", TAURI_WEBVIEW_AUTOMATION: "true", DBUS_SESSION_BUS_ADDRESS: "disabled:",
  } });
  await until(() => fetch(`http://127.0.0.1:${webdriver}/status`).then(() => true, () => false), "WebKitWebDriver");

  await app.start();
  await shown("form.join-home");
  await shown(".phone-scan");
  await picture("01-first-start");
  done("the first start asks for a code, and offers to scan it");

  await type("[name=joinCode]", "ABC");
  await press("Connect");
  await text("That isn’t a code");
  await js("document.querySelector('[name=joinCode]').select()");
  done("half a code isn't one");

  // The camera is made up, but the page asks for it as it does on a phone.
  await js(`const { core } = window.__TAURI__, real = core.invoke; window.asked = [];
    const made = { ...core, invoke: (command, more) => {
      if (!command.startsWith("plugin:barcode-scanner|")) return real(command, more);
      const what = command.split("|")[1];
      window.asked.push(what);
      if (what === "scan") return new Promise((then) => { window.see = (content) => then({ content }); });
      return Promise.resolve(what.endsWith("permissions") ? { camera: window.mayScan ?? "granted" } : null);
    } };
    Object.defineProperty(window, "__TAURI__", { value: { ...window.__TAURI__, core: made }, configurable: true })`);
  const isFaked = await js("return window.__TAURI__.core.invoke('plugin:barcode-scanner|cancel').then(() => true, () => false)");
  if (isFaked) {
    await js("window.mayScan = 'denied'");
    await click(".phone-scan");
    await text("may not use the camera").catch(() => shown(".phone-sheet"));
    await picture("02-camera-not-allowed");
    await press("Cancel");
    await js("window.mayScan = 'granted'");
    await click(".phone-scan");
    await shown(".phone-camera");
    check(!await isShown(".window"), "the page makes room for the camera");
    await picture("03-scanning");
    check(await js("return guccibotPhone.back()"), "back leaves the camera");
    await gone(".phone-camera");
    await click(".phone-scan");
    await js("window.see('https://example.com')");
    await shown(".phone-sheet");
    await press("OK");
    done("scanning asks for the camera, can be left, and knows its own codes (made-up camera)");
  } else console.log(" -  the camera couldn't be made up here");

  const { code } = await invite();
  await js("const it = document.querySelector('[name=joinCode]'); it.focus(); it.select()");
  await type("[name=joinCode]", code.replace("-", "").toLowerCase());
  await picture("04-code");
  await press("Connect");
  await shown(".writing textarea");
  await text("The dashboard tests are running");
  await picture("05-chat");
  done("a typed code joins the home over the relay, and shows its chat");

  check(!await isShown('[aria-label="Microphone Settings…"], [aria-label="Dictate"], [aria-label="Call"]'), "there's no microphone");
  await home.said(/did .*"look".*true|did .*true.*"look"/);
  done("no microphone or call button, and the home knows that someone looks");

  await type(".writing textarea", "How are the tests?");
  await press("Send Message");
  await text("How are the tests?");
  await picture("06-sent");
  await text("once the tests are through");
  await picture("07-answered");
  done("a message goes out and its answer comes in");

  const small = join(scratch, "beach.png"), big = join(scratch, "holiday.png");
  writeFileSync(small, noise(320, 240));
  writeFileSync(big, noise(3600, 2400));
  await press("Attach Images");
  await shown(".phone-sheet");
  await picture("08-add-picture");
  await givePicture(small);
  await shown(".images img");
  await press("Attach Images");
  await givePicture(big);
  const took = await home.said(/^took paste_image .*holiday\.jpg/);
  check(Number(took.split(" ").at(-1)) < 15_000_000, "a big picture is made smaller");
  await until(() => js("return [...document.querySelectorAll('.images img')].filter((it) => it.naturalWidth).length === 2"), "both pictures to come back from the home");
  await type(".writing textarea", "From the weekend");
  await picture("09-pictures");
  await press("Send Message");
  await text("nice picture");
  await until(() => js("return [...document.querySelectorAll('.images img')].every((it) => it.naturalWidth)"), "the pictures in the chat");
  await picture("10-picture-sent");
  done("pictures go into a message, a 25 MB one as a smaller JPEG, and show in the chat");

  home.tell("ask");
  await click(".toggle");
  await shown("dialog[open]");
  await picture("11-bots");
  check(await js("return guccibotPhone.back()"), "back closes the list");
  await gone("dialog[open]");
  check(!await js("return guccibotPhone.back()"), "back in the chat leaves the app");
  done("the bots of the home are in the list, and back closes it");

  await js("window.__TAURI__.event.emit('menu', 'settings')");
  await shown(".app-settings");
  await picture("12-settings");
  check(!await isShown('.row[title^="What GucciBot wrote down"]'), "no logs folder on a phone");
  const theme = async (name) => {
    await js("const it = document.querySelector('select[aria-label=Appearance]'); it.value = arguments[0]; it.dispatchEvent(new Event('change', { bubbles: true }))", name);
    await until(() => js("return document.documentElement.style.colorScheme === arguments[0]", name), `the ${name} appearance`);
  };
  await theme("light");
  await picture("13-settings-light");
  check(await js("return guccibotPhone.back()"), "back closes Settings");
  await gone(".app-settings");
  await picture("14-chat-light");
  done("the phone has its own appearance");

  await home.end();
  await shown(".away > div", 30_000);
  await type(".writing textarea", "Are you there?");
  await picture("15-home-gone");
  await press("Send Message");
  await text("Sends when Mac mini is back");
  await picture("16-held");
  home = await startHome();
  await gone(".away > div", 40_000);
  await home.said(/did .*"submit"/);
  await text("Are you there?");
  await picture("17-home-back");
  done("without its home the chat stays, and what was written goes out once it's back");

  await app.stop();
  await app.start();
  await shown(".writing textarea");
  check(await js("return document.documentElement.style.colorScheme") === "light", "the appearance is kept");
  done("after a new start the phone is still joined");

  const { link } = await invite();
  await js("window.__TAURI__.event.emit('deep-link://new-url', [arguments[0]])", link);
  await until(() => js("return document.querySelector('[name=joinCode]')?.value === arguments[0]", link), "the link in the field");
  await pause(700);
  check(await js("return document.querySelector('.join-home .primary').disabled === false"), "it's still up to the user to join");
  await picture("18-link");
  done("a link that opens the app only fills the field");

  await press("Forget Mac mini");
  await shown("dialog[open]");
  await picture("19-forget");
  await press("Forget");
  await shown("form.join-home");
  await gone(".writing textarea");
  await picture("20-forgotten");
  done("a forgotten home is gone, and the phone asks for a code again");
  await app.stop();
}

try {
  await drive();
  console.log(`\nIt all worked. The pictures are in ${pictures}.`);
} catch (error) {
  await picture("99-stuck").catch(() => {});
  fail(error);
} finally {
  if (process.exitCode) await app.stop().catch(() => {});
  for (const child of children) {
    child.stdin?.end();
    child.kill();
  }
  rmSync(scratch, { recursive: true, force: true });
  setTimeout(() => process.exit(), 1000).unref();
}
