// The bots' faces, as drawn by BotFace and IconFace in Swift. All sizes are for a face of 1000 by 1000.
import { html, useEffect, useRef } from "./preact.js";
import { iconAddress, levels } from "./app.js";

/** The first is the app's own color. The rest tell the user's other bots apart. */
const colors = [[5, 250, 255], [255, 184, 82], [82, 250, 156], [194, 140, 255], [255, 115, 179], [92, 184, 255]];
export const faceColor = (bot) => colors[bot.color % colors.length];

const calm = matchMedia("(prefers-reduced-motion: reduce)");
const scheme = matchMedia("(prefers-color-scheme: dark)");
const isDark = () => scheme.matches || getComputedStyle(document.documentElement).colorScheme === "dark";

const layer = (width, height = width) => Object.assign(document.createElement("canvas"), { width, height });
const scaled = (canvas) => {
  const context = canvas.getContext("2d");
  context.scale(canvas.width / 1000, canvas.width / 1000);
  return context;
};

// A quarter of the face's outline from its middle: each point, and how much it moves when the outline shrinks by one.
const corner = [
  [440, 0, 1, 0], [440, 33.875, 1, 0.04], [440, 82.496, 1, 0.18], [416.253, 144.816, 0.925, 0.3685], [386.408, 226.815, 0.831, 0.627],
  [321.815, 291.408, 0.627, 0.831], [239.816, 321.253, 0.3685, 0.925], [168.798, 345, 0.18, 1], [105.785, 345, 0.04, 1], [0, 345, 0, 1],
];

function outline(inset) {
  const quarter = corner.map(([x, y, dx, dy]) => [x - dx * inset, y - dy * inset]), back = [...quarter].reverse();
  const flip = (points, x, y) => points.slice(1).map((it) => [500 + it[0] * x, 500 + it[1] * y]);
  const points = [...flip(quarter, 1, 1), ...flip(back, -1, 1), ...flip(quarter, -1, -1), ...flip(back, 1, -1)];
  const path = new Path2D();
  path.moveTo(940 - inset, 500);
  for (let i = 0; i < points.length; i += 3) path.bezierCurveTo(...points[i], ...points[i + 1], ...points[i + 2]);
  path.closePath();
  return path;
}

function drawGlass(side, dark) {
  const canvas = layer(side), context = scaled(canvas);
  const violet = [156, 33, 255], blue = [5, 135, 255], ink = [3, 3, 11], black = [0, 0, 0], white = [255, 255, 255];
  // Apple's own two, which are a little different in the dark.
  const indigo = dark ? [109, 124, 255] : [97, 85, 245], cyan = dark ? [60, 211, 254] : [0, 192, 232];
  const band = (inset, stops) => {
    const gradient = context.createLinearGradient(75, 650, 925, 350);
    stops.forEach((color, i) => gradient.addColorStop(i / (stops.length - 1), `rgb(${color})`));
    context.fillStyle = gradient;
    context.fill(outline(inset));
  };
  band(0, [violet, white, violet, white, blue, cyan]);
  band(5, [violet, ink, indigo, ink, blue]);
  band(15, [black, ink, black]);
  band(20, [violet, white, blue]);
  band(23, [ink, black, ink]);

  // Reflected light on the curved edges fades into the black display. WebKit can't blur on a canvas, but it
  // can throw a blurred shadow, here from the right half to the left. A shadow has one color, so the light is
  // made of thin strips next to each other.
  const edge = layer(side), line = scaled(edge), middle = outline(12);
  line.lineWidth = 49;
  const rim = layer(2 * side, side), glow = rim.getContext("2d"), stops = [violet, ink, indigo, ink, blue], strip = 1000 / Math.min(50, side);
  glow.globalCompositeOperation = "lighter";
  glow.shadowBlur = 58 * side / 1000;
  glow.shadowOffsetX = -side;
  for (let x = 0; x < 1000; x += strip) {
    const at = Math.min(3.999, Math.max(0, (x + strip / 2 - 90) / 820 * 4)), i = Math.floor(at);
    glow.shadowColor = `rgb(${stops[i].map((from, c) => from + (stops[i + 1][c] - from) * (at - i))})`;
    line.save();
    line.clearRect(0, 0, 1000, 1000);
    line.beginPath();
    line.rect(x, 0, strip, 1000);
    line.clip();
    line.stroke(middle);
    line.restore();
    glow.drawImage(edge, side, 0);
  }
  context.clip(outline(23));
  context.drawImage(rim, 0, 0, side, side, 0, 0, 1000, 1000);
  const light = (x, y, radius, color, opacity) => {
    const gradient = context.createRadialGradient(x, y, 0, x, y, radius);
    gradient.addColorStop(0, `rgba(${color},${opacity})`);
    gradient.addColorStop(1, `rgba(${color},0)`);
    context.fillStyle = gradient;
    context.fillRect(60, 155, 880, 690);
  };
  light(750, 110, 306, indigo, 0.5);
  light(250, 122, 325, violet, 0.5);
  context.clip(new Path2D("M106 383C245 273 690 235 905 355L890 140L120 140Z"));
  light(280, 136, 310, white, 1);
  light(530, 22, 305, white, 0.67);
  return canvas;
}

const blinkEvery = 4.2, blinkLength = 0.13;
const glasses = {};
const features = layer(1);

/** Draws a face that fills the canvas. `points` is its width on the page. */
export function drawFace(canvas, points, color, mood = "awake", time = 1, volume = 0) {
  const side = canvas.width, dark = isDark(), small = points <= 32;
  const asleep = mood === "asleep", alert = mood === "listening", speaking = mood === "speaking";
  const closed = asleep || (mood === "awake" && time % blinkEvery < blinkLength);
  const height = closed ? 32 : alert ? 282 + 42 * volume : 254, width = alert ? 166 : 148;

  features.width = features.height = side;
  const pen = scaled(features);
  pen.translate(mood === "thinking" ? 48 * gaze(time) : 0, mood === "thinking" ? -57 : speaking ? nod(time) * 9 : 0);
  pen.fillStyle = pen.strokeStyle = `rgb(${color})`;
  pen.lineCap = pen.lineJoin = "round";
  for (const x of [316, 684]) {
    const eye = new Path2D();
    eye.roundRect(x - width / 2, 500 - height / 2, width, height, Math.min(height, width) / 2);
    if (x > 500 || closed || alert) {
      pen.fill(eye);
      continue;
    }
    pen.save();
    pen.clip(new Path2D("M195 414L411 465L411 660L195 660Z"));
    pen.fill(eye);
    pen.restore();
    pen.lineWidth = small ? 52 : 35;
    pen.stroke(new Path2D("M195 414L411 465"));
  }
  pen.lineWidth = small ? 53 : 32;
  if (speaking) {
    const opening = 33 + 85 * Math.abs(Math.sin(time * 10) * Math.cos(time * 3.8));
    const mouth = new Path2D(`M428 615Q500 635 572 605Q505 ${640 + opening * 1.6} 428 615Z`);
    pen.fill(mouth);
    pen.stroke(mouth);
  } else pen.stroke(new Path2D(`M440 632Q512 ${asleep ? 635 : 665} 560 ${alert || asleep ? 632 : 596}`));

  // The face goes on first and the glass behind it, so a sleeping face can fade together with its glow.
  const context = canvas.getContext("2d");
  context.clearRect(0, 0, side, side);
  context.save();
  context.shadowColor = `rgba(${color},0.65)`;
  context.shadowBlur = 32 * side / 1000;
  context.drawImage(features, 0, 0);
  context.restore();
  if (asleep) {
    context.globalCompositeOperation = "destination-in";
    context.fillStyle = "rgba(0,0,0,0.5)";
    context.fillRect(0, 0, side, side);
  }
  context.globalCompositeOperation = "destination-over";
  context.drawImage(glasses[`${side} ${dark}`] ??= drawGlass(side, dark), 0, 0);
  context.globalCompositeOperation = "source-over";
}

const gaze = (time) => Math.tanh(2 * Math.sin(time * 2.3));
const nod = (time) => Math.sin(time * 5);

// Seconds, counted as Swift does, so every face blinks at the same moment. Demos show them all at the same time.
const now = () => window.demo ? 1 : Date.now() / 1000 - 978307200;
const stills = {};

/**
 * The face of a bot, or its own icon. `still` never moves, and `live` follows the microphone while listening.
 * A picture can't blink or talk, so it moves as a whole to show what the bot is doing.
 */
export function Face({ bot, size, mood = "awake", still = false, live = false }) {
  const place = useRef(), color = faceColor(bot), address = bot.icon == null ? null : iconAddress(bot);
  const moves = !still && (mood === "thinking" || mood === "speaking");
  const blinks = !still && !address && mood === "awake";
  const hears = live && mood === "listening";

  useEffect(() => {
    if (still && address) return;
    const [picture] = place.current.children;
    let timer;
    const draw = () => {
      clearTimeout(timer);
      const time = calm.matches || !(moves || blinks) ? 1 : now();
      const volume = hears && !calm.matches ? Math.min(1, Math.max(0, levels.last.at(-1))) : 0;
      if (address) {
        const turn = moves && !calm.matches && mood === "thinking" ? Math.sin(time * 2.2) * 6 : 0;
        const grow = moves && !calm.matches && mood === "speaking" ? Math.abs(Math.sin(time * 7)) * 0.05 : 0;
        picture.style.transform = `rotate(${turn}deg) scale(${1 + grow})`;
        place.current.style.setProperty("--level", hears ? levels.last.at(-1) : 0);
      } else {
        const side = Math.round(size * devicePixelRatio);
        if (still) {
          const canvas = layer(side);
          picture.src = stills[`${color} ${mood} ${size} ${side} ${isDark()}`] ??= (drawFace(canvas, size, color, mood), canvas.toDataURL());
          return;
        }
        if (picture.width !== side) picture.width = picture.height = side;
        drawFace(picture, size, color, mood, time, volume);
        const turn = mood === "thinking" ? gaze(time) * 9 : 0, grow = volume * 0.055 + (mood === "speaking" ? nod(time) * 0.008 : 0);
        picture.style.transform = `perspective(${size / 0.35}px) rotateY(${turn}deg) scale(${1 + grow})`;
      }
      if (calm.matches || document.hidden) return;
      if (moves) timer = setTimeout(draw, 1000 / 30);
      // A hair late, so rounding never lands on the wrong side.
      const blink = time % blinkEvery;
      if (blinks) timer = setTimeout(draw, ((blink < blinkLength ? blinkLength : blinkEvery) - blink) * 1000 + 5);
    };
    draw();
    // The window may also move to a screen with other pixels.
    const pixels = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
    if (hears) levels.watchers.add(draw);
    for (const it of [calm, scheme, pixels]) it.addEventListener("change", draw);
    document.addEventListener("visibilitychange", draw);
    return () => {
      clearTimeout(timer);
      levels.watchers.delete(draw);
      for (const it of [calm, scheme, pixels]) it.removeEventListener("change", draw);
      document.removeEventListener("visibilitychange", draw);
    };
  }, [color, address, size, mood, still, live]);

  return html`<span class=${`face ${mood}`} ref=${place} style=${{ width: size, height: size, "--color": `rgb(${color})` }} aria-hidden="true">
    ${address ? html`<img src=${address} alt="" />` : still ? html`<img alt="" />` : html`<canvas />`}
  </span>`;
}
