// Makes the bots' bodies in ui/faces from the SeaGlass artwork, in every color of ui/faces.json:
// `node app/look/faces.mjs SeaGlass/PNG Tide-Desktop`. From the second folder come GucciBot's own icons in the same
// colors, in ui/app-icons. The artwork isn't in the repository. Set CHROME to the browser's path if it isn't found.
//
// Each body is the artwork without its eyes, which the app draws so they can move. A body keeps the colors of its own
// artwork in the color made from it. In the others, it takes the shades of the artwork that color was made from and
// keeps its own light.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const folders = process.argv.slice(2);
if (folders.length !== 2) throw new Error("Which folders have the artwork?");
const art = Object.fromEntries(folders.flatMap((folder) =>
  readdirSync(folder).map((file) => [/([A-Za-z]+)\.png$/.exec(file)?.[1], join(folder, file)])));
const catalogPath = fileURLToPath(new URL("../ui/faces.json", import.meta.url));
const made = { body: new URL("../ui/faces/", import.meta.url), icon: new URL("../ui/app-icons/", import.meta.url) };

// Bots keep the number of their shape, so new ones go at the end. The numbers are where the eyes are in the artwork.
const shapes = [
  { name: "Berry", eyes: [[237, 232], [324, 231]], radius: 41 },
  { name: "Mint", eyes: [[147, 238], [230, 235]], radius: 40 },
  { name: "Bloom", eyes: [[226, 262], [309, 261]], radius: 39 },
  { name: "Tide", eyes: [[239, 251], [320, 251]], radius: 39 },
  { name: "Flare", eyes: [[235, 253], [316, 255]], radius: 39 },
  { name: "Nimbus", eyes: [[193, 253], [276, 250]], radius: 39 },
  { name: "Prism", eyes: [[212, 235], [295, 235]], radius: 40 },
  { name: "Nova", eyes: [[236, 241], [318, 240]], radius: 39 },
  { name: "Coral", eyes: [[173, 247], [254, 245]], radius: 39 },
  { name: "Ember", eyes: [[186, 262], [267, 262]], radius: 39 },
  { name: "Pulse", eyes: [[211, 246], [292, 246]], radius: 39 },
  { name: "Luna", eyes: [[111, 248], [193, 247]], radius: 39 },
];

// The artwork for Windows is only the body. In the one for the Mac it's on a tile, smaller and further in.
const app = { name: "Windows", eyes: [[245, 251], [350.5, 251]], radius: 48 };
const tile = { name: "macOS", scale: .7011, x: 76.74, y: 76.52 };

const browser = [
  process.env.CHROME,
  "/usr/bin/google-chrome",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
].find((path) => path && existsSync(path));

/** Runs in the page. */
async function make({ shapes, colors, app, tile }) {
  const size = 512, side = 288, steps = 48;
  const linear = (v) => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
  const encoded = (v) => 255 * (v <= .0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - .055);
  const toLab = (r, g, b) => {
    [r, g, b] = [linear(r), linear(g), linear(b)];
    const l = Math.cbrt(.4122214708 * r + .5363325363 * g + .0514459929 * b);
    const m = Math.cbrt(.2119034982 * r + .6806995451 * g + .1073969566 * b);
    const s = Math.cbrt(.0883024619 * r + .2817188376 * g + .6299787005 * b);
    return [.2104542553 * l + .793617785 * m - .0040720468 * s, 1.9779984951 * l - 2.428592205 * m + .4505937099 * s,
      .0259040371 * l + .7827717662 * m - .808675766 * s];
  };
  const toLinear = ([L, a, b]) => {
    const l = (L + .3963377774 * a + .2158037573 * b) ** 3, m = (L - .1055613458 * a - .0638541728 * b) ** 3;
    const s = (L - .0894841775 * a - 1.291485548 * b) ** 3;
    return [4.0767416621 * l - 3.3077115913 * m + .2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - .3413193965 * s,
      -.0041960863 * l - .7034186147 * m + 1.707614701 * s];
  };
  /** A color the screen can't show loses saturation, not its shade. */
  const toRgb = ([L, a, b]) => {
    L = Math.max(0, Math.min(1, L));
    let low = 0, high = 1;
    const fits = (k) => toLinear([L, a * k, b * k]).every((v) => v > -.002 && v < 1.002);
    if (fits(1)) low = 1;
    else for (let i = 0; i < 9; i++) fits((low + high) / 2) ? low = (low + high) / 2 : high = (low + high) / 2;
    return toLinear([L, a * low, b * low]).map((v) => encoded(Math.max(0, Math.min(1, v))));
  };

  async function read(name) {
    const image = new Image();
    image.src = `/art/${name}`;
    await image.decode();
    const paper = new OffscreenCanvas(size, size).getContext("2d", { willReadFrequently: true });
    paper.imageSmoothingQuality = "high";
    paper.drawImage(image, 0, 0, size, size);
    return paper;
  }

  /** Fills these points with the smoothest surface that meets what is around them. */
  function smooth(lab, hidden, start, rounds) {
    for (const i of hidden) lab.set(start, i * 3);
    for (let round = 0; round < rounds; round++) for (const i of hidden) for (let c = 0; c < 3; c++) {
      const at = i * 3 + c, mean = (lab[at - 3] + lab[at + 3] + lab[at - size * 3] + lab[at + size * 3]) / 4;
      lab[at] += 1.92 * (mean - lab[at]);
    }
  }

  async function open({ name, eyes, radius }) {
    const { data } = (await read(name)).getImageData(0, 0, size, size), lab = new Float32Array(size * size * 3), hidden = [];
    let [left, top, right, bottom] = [size, size, 0, 0];
    for (let y = 0, i = 0; y < size; y++) for (let x = 0; x < size; x++, i++) {
      const alpha = data[i * 4 + 3];
      if (alpha > 24) [left, top, right, bottom] = [Math.min(left, x), Math.min(top, y), Math.max(right, x + 1), Math.max(bottom, y + 1)];
      lab.set(toLab(data[i * 4], data[i * 4 + 1], data[i * 4 + 2]), i * 3);
      if (alpha > 200 && eyes.some(([ex, ey]) => Math.hypot(x - ex, y - ey - 2) < radius + 8)) hidden.push(i);
    }
    // The body behind the eyes.
    const start = [0, 0, 0], around = [];
    for (let i = 0; i < size * size; i++) {
      const x = i % size, y = i / size | 0;
      const near = Math.min(...eyes.map(([ex, ey]) => Math.hypot(x - ex, y - ey - 2)));
      if (data[i * 4 + 3] > 200 && near >= radius + 8 && near < radius + 12) around.push(i);
    }
    for (const i of around) for (let c = 0; c < 3; c++) start[c] += lab[i * 3 + c] / around.length;
    smooth(lab, hidden, start, 900);
    // The artwork has dark dots along some of its edges.
    for (let round = 0; round < 3; round++) for (let i = size + 1; i < size * (size - 1) - 1; i++) {
      if (!data[i * 4 + 3]) continue;
      const near = [i - 1, i + 1, i - size, i + size, i - size - 1, i - size + 1, i + size - 1, i + size + 1];
      if (near.every((at) => data[at * 4 + 3] > 200)) continue;
      const light = near.filter((at) => data[at * 4 + 3] > 200).sort((a, b) => lab[b * 3] - lab[a * 3])[1];
      if (light != null && lab[i * 3] < lab[light * 3] - .06) lab.copyWithin(i * 3, light * 3, light * 3 + 3);
    }

    // How far each point is along the artwork's own shades, from the deep color on top to the glow below.
    const solid = [];
    for (let i = 0; i < size * size; i++) if (data[i * 4 + 3] > 250) solid.push(i);
    const height = bottom - top, mean = [0, 0, 0], low = [0, 0, 0], middle = [0, 0, 0];
    let lows = 0, middles = 0;
    for (const i of solid) {
      const down = ((i / size | 0) - top) / height;
      for (let c = 0; c < 3; c++) {
        mean[c] += lab[i * 3 + c] / solid.length;
        if (down > .8) low[c] += lab[i * 3 + c];
        else if (down > .15 && down < .55) middle[c] += lab[i * 3 + c];
      }
      if (down > .8) lows++; else if (down > .15 && down < .55) middles++;
    }
    let axis = low.map((v, c) => v / lows - middle[c] / middles);
    const length = Math.hypot(...axis);
    axis = axis.map((v) => v / length);
    let along = new Float32Array(size * size);
    for (let i = 0; i < size * size; i++) for (let c = 0; c < 3; c++) along[i] += (lab[i * 3 + c] - mean[c]) * axis[c];
    // Without its grain, which would become specks of another color. The light of each point still has it.
    for (const step of [1, size, 1, size]) {
      const soft = new Float32Array(size * size);
      for (let i = 0; i < size * size; i++) {
        if (!data[i * 4 + 3]) continue;
        let sum = 0, count = 0;
        for (let at = i - 6 * step; at <= i + 6 * step; at += step) if (data[at * 4 + 3] > 128) { sum += along[at]; count++; }
        soft[i] = count ? sum / count : along[i];
      }
      along = soft;
    }
    const order = Float32Array.from(solid, (i) => along[i]).sort();
    const rank = (v) => {
      let [a, b] = [0, order.length];
      while (a < b) order[(a + b) >> 1] < v ? a = ((a + b) >> 1) + 1 : b = (a + b) >> 1;
      return a / order.length;
    };
    const ramp = Array.from({ length: steps }, () => [0, 0, 0, 0]);
    for (let i = 0; i < size * size; i++) along[i] = rank(along[i]);
    for (const i of solid) {
      const step = ramp[Math.min(steps - 1, along[i] * steps | 0)];
      for (let c = 0; c < 3; c++) step[c] += lab[i * 3 + c];
      step[3]++;
    }
    const shades = ramp.map(([L, a, b, count]) => [L / count, a / count, b / count]);
    const even = shades.map((_, i) => [0, 1, 2].map((c) => {
      const near = shades.slice(Math.max(0, i - 2), i + 3);
      return near.reduce((sum, shade) => sum + shade[c], 0) / near.length;
    }));
    return { data, lab, along, shades: even, box: [left, top, right, bottom] };
  }

  const shadeAt = (shades, t) => {
    const at = Math.max(0, Math.min(steps - 1, t * steps - .5)), i = Math.floor(at), next = shades[Math.min(steps - 1, i + 1)];
    return shades[i].map((v, c) => v + (next[c] - v) * (at - i));
  };

  /** The body in this color, without eyes. */
  function paint({ data, lab, along, shades }, color, isOwn) {
    const { turn, chroma } = change(color);
    const target = opened[color.art].shades.map(turned(turn, chroma));
    const paper = new OffscreenCanvas(size, size).getContext("2d"), result = paper.createImageData(size, size);
    for (let i = 0; i < size * size; i++) {
      const alpha = data[i * 4 + 3];
      if (!alpha) continue;
      let shade = [lab[i * 3], lab[i * 3 + 1], lab[i * 3 + 2]];
      if (!isOwn) {
        const light = shade[0] - shadeAt(shades, along[i])[0], [L, a, b] = shadeAt(target, along[i]);
        const pale = 1 - Math.max(0, Math.min(.85, light * 2.2));
        shade = [L + light * .9, a * pale, b * pale];
      }
      result.data.set(toRgb(shade), i * 4);
      result.data[i * 4 + 3] = alpha;
    }
    paper.putImageData(result, 0, 0);
    return paper.canvas;
  }
  const change = ({ turn = 0, chroma = 1 }) => ({ turn: turn * Math.PI / 180, chroma });
  const turned = (turn, chroma) => ([L, a, b]) =>
    [L, chroma * (a * Math.cos(turn) - b * Math.sin(turn)), chroma * (a * Math.sin(turn) + b * Math.cos(turn))];
  const isOwnOf = (name, color) => color.art === name && !color.turn && color.chroma == null;
  const save = async (canvas, path) =>
    fetch(path, { method: "POST", body: await canvas.convertToBlob({ type: "image/webp", quality: .9 }) });

  const opened = {};
  for (const shape of shapes) opened[shape.name] = await open(shape);
  const found = [];
  for (const [number, shape] of shapes.entries()) {
    const [left, top, right, bottom] = opened[shape.name].box;
    const room = Math.max(right - left, bottom - top) * 1.03, x0 = (left + right - room) / 2, y0 = (top + bottom - room) / 2;
    for (const [id, color] of colors.entries()) {
      const drawn = new OffscreenCanvas(side, side), pen = drawn.getContext("2d");
      pen.imageSmoothingQuality = "high";
      pen.drawImage(paint(opened[shape.name], color, isOwnOf(shape.name, color)), x0, y0, room, room, 0, 0, side, side);
      await save(drawn, `/body/${number}-${id}.webp`);
    }
    const place = (v) => +(v / room * 100).toFixed(2);
    found.push({ name: shape.name, eyes: shape.eyes.map(([x, y]) => [place(x - x0), place(y - y0)]), radius: place(shape.radius) });
  }

  // GucciBot's own icons. What's behind the body on the tile is painted over with what's around it, so none of the
  // blue shows at the edges.
  const body = await open(app), original = (await read(app.name)).canvas, whole = await read(tile.name);
  for (let i = 3; i < body.data.length; i += 4) if (body.data[i] < 24) body.data[i] = 0;
  const { data: back } = whole.getImageData(0, 0, size, size), backLab = new Float32Array(size * size * 3), hidden = [];
  for (let i = 0; i < size * size; i++) {
    backLab.set(toLab(back[i * 4], back[i * 4 + 1], back[i * 4 + 2]), i * 3);
    const x = i % size, y = i / size | 0;
    const covers = [[0, 0], [5, 0], [-5, 0], [0, 5], [0, -5]].some(([dx, dy]) => {
      const bx = Math.round((x + dx - tile.x) / tile.scale), by = Math.round((y + dy - tile.y) / tile.scale);
      return bx >= 0 && by >= 0 && bx < size && by < size && body.data[(by * size + bx) * 4 + 3];
    });
    if (covers) hidden.push(i);
  }
  smooth(backLab, hidden, [.3, 0, -.06], 700);
  const hueOf = (shades) => {
    const [a, b] = [1, 2].map((c) => shades.reduce((sum, shade) => sum + shade[c], 0));
    return Math.atan2(b, a) * 180 / Math.PI;
  };
  const tileHue = hueOf(Array.from({ length: size * size }, (_, i) => back[i * 4 + 3] ? backLab.subarray(i * 3, i * 3 + 3) : [0, 0, 0]));
  // A dark yellow is olive, so yellow gets a brown tile.
  const hueBehind = ({ art }) => { const hue = hueOf(opened[art].shades); return hue > 80 && hue < 115 ? 70 : hue; };
  for (const [id, color] of colors.entries()) {
    const isOwn = isOwnOf("Tide", color);
    const bare = new OffscreenCanvas(size, size), pen = bare.getContext("2d");
    pen.drawImage(paint(body, color, isOwn), 0, 0);
    for (const [x, y] of app.eyes) {
      const shadow = pen.createRadialGradient(x, y + 4, app.radius * .9, x, y + 4, app.radius * 1.2);
      shadow.addColorStop(0, "rgb(0 0 0 / .4)");
      shadow.addColorStop(1, "transparent");
      pen.fillStyle = shadow;
      pen.fillRect(x - 80, y - 80, 160, 160);
    }
    pen.beginPath();
    for (const [x, y] of app.eyes) {
      pen.moveTo(x + app.radius, y);
      pen.arc(x, y, app.radius, 0, 7);
    }
    pen.clip();
    pen.drawImage(original, 0, 0);
    await save(isOwn ? original : bare, `/icon/windows-${id}.webp`);

    const paper = new OffscreenCanvas(size, size).getContext("2d"), result = paper.createImageData(size, size);
    const move = turned((hueBehind(color) - tileHue) * Math.PI / 180, color.chroma ?? 1);
    for (let i = 0; i < size * size; i++) {
      if (!back[i * 4 + 3]) continue;
      result.data.set(toRgb(move(backLab.subarray(i * 3, i * 3 + 3))), i * 4);
      result.data[i * 4 + 3] = back[i * 4 + 3];
    }
    paper.putImageData(result, 0, 0);
    paper.imageSmoothingQuality = "high";
    paper.drawImage(bare, tile.x, tile.y, size * tile.scale, size * tile.scale);
    await save(isOwn ? whole.canvas : paper.canvas, `/icon/mac-${id}.webp`);
  }
  await fetch("/done", { method: "POST", body: JSON.stringify(found) });
}

const catalog = JSON.parse(readFileSync(catalogPath));
const profile = mkdtempSync(join(tmpdir(), "guccibot-faces-"));
const server = createServer(async (request, response) => {
  const name = request.url.split("/").at(-1);
  if (request.url.startsWith("/art/")) return response.end(readFileSync(art[name]));
  if (request.method !== "POST") {
    response.setHeader("content-type", "text/html");
    const page = `(${make})(${JSON.stringify({ shapes, colors: catalog.colors, app, tile })}).catch((error) => fetch("/failed", { method: "POST", body: error.stack }))`;
    return response.end(`<!doctype html><meta charset="utf-8"><script type="module">${page}</script>`);
  }
  const body = Buffer.concat(await request.toArray());
  response.end();
  if (name.endsWith(".webp")) return writeFileSync(new URL(name, made[request.url.split("/")[1]]), body);
  if (name === "failed") {
    console.error(`${body}`);
    process.exitCode = 1;
  } else {
    // One line for each color and shape, so a change to one is easy to read.
    const rows = (list) => `[\n    ${list.map((row) => JSON.stringify(row)).join(",\n    ")}\n  ]`;
    writeFileSync(catalogPath, `{\n  "colors": ${rows(catalog.colors)},\n  "shapes": ${rows(JSON.parse(body))}\n}\n`);
  }
  chrome.kill();
  server.close();
  server.closeAllConnections();
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const chrome = spawn(browser, ["--headless", "--disable-gpu", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
  `http://127.0.0.1:${server.address().port}/`], { stdio: "ignore" });
chrome.on("exit", () => rmSync(profile, { recursive: true, force: true, maxRetries: 5 }));
