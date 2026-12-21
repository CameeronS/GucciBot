// Our own icons, drawn to sit where Apple's do in the Swift app: as large, and with lines as thick.
import { html } from "./preact.js";

const stand = html`<path d="M7.1 10.4V11.6A4.9 4.9 0 0 0 16.9 11.6V10.4M12 16.5V19.2M8.6 19.35H15.4" />`;
// What's left of the microphone next to the slash, with a gap on both sides.
const gap = html`<mask id="gap"><rect width="24" height="24" fill="#fff" stroke="none" /><path stroke="#000" stroke-width="3.5" d="M2 1.45L22 21.4" /></mask>`;

// On a square of 24, for text of 15. `fill` is for the solid parts, `line` for the width of the lines.
const shapes = {
  expand: { line: 1.8, paths: html`<path d="M9 5H5v4m10-4h4v4M5 15v4h4m10-4v4h-4" />` },
  trash: { line: 1.65, paths: html`<path d="M4 6h16M9 6V3h6v3M6 6l1 14h10l1-14M10 10v6m4-6v6" />` },
  tag: { line: 1.65, paths: html`<path d="M16 8v5a2.5 2.5 0 0 0 5 0v-1a9 9 0 1 0-4 7.5"/><circle cx="12" cy="12" r="4"/>` },
  ungroup: { line: 1.65, paths: html`<path d="M14 6V4H4v16h10v-2m-4-6h11m-4-4 4 4-4 4"/>` },
  folder: { line: 1.7, paths: html`<path d="M3 7V5a2 2 0 0 1 2-2h5l3 3h6a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Zm0 2h18"/>` },
  cube: { line: 1.7, paths: html`<path d="m12 2 9 5v10l-9 5-9-5V7Zm-9 5 9 5 9-5m-9 5v10"/>` },
  sliders: { line: 1.8, paths: html`<path d="M3 7h3m5 0h10M3 17h10m5 0h3"/><circle cx="8.5" cy="7" r="2.5"/><circle cx="15.5" cy="17" r="2.5"/>` },
  robot: { line: 1.7, paths: html`<rect x="4" y="6.5" width="16" height="13" rx="4"/><path d="M12 3v3.5M9 12v2m6-2v2M2 12v2m20-2v2"/>` },
  lock: { line: 1.8, paths: html`<rect x="4.5" y="10" width="15" height="11" rx="2.5"/><path d="M7.5 10V7a4.5 4.5 0 0 1 9 0v3M12 14.5v2"/>` },
  bell: { line: 1.7, paths: html`<path d="M5.5 10a6.5 6.5 0 0 1 13 0c0 5 2 5 2 7H3.5c0-2 2-2 2-7ZM10 20q2 2 4 0"/>` },
  monitor: { line: 1.7, paths: html`<rect x="2.5" y="4" width="19" height="13" rx="2.5"/><path d="M12 17v3.5m-4 0h8M7 9l2 2-2 2m5 0h4"/>` },
  plug: { line: 1.8, paths: html`<path d="M9 3v5m6-5v5M5 8h14M6 8v3a6 6 0 0 0 12 0V8m-6 9v4"/>` },
  environments: { line: 1.7, paths: html`<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5a13 13 0 0 1 0 17M12 3.5a13 13 0 0 0 0 17"/>` },
  palette: { line: 1.8, paths: html`<circle cx="12" cy="12" r="9"/><path class="fill" d="M12 3a9 9 0 0 0 0 18Z"/>` },
  key: { line: 1.8, paths: html`<path d="M10 10a5.8 5.8 0 1 1 4 4l-3 3H8v3H3v-3Z"/><circle class="fill" cx="16.5" cy="7.5" r="1.25"/>` },
  brain: { line: 1.7, paths: html`<rect x="5" y="5" width="14" height="14" rx="3"/><rect x="9" y="9" width="6" height="6" rx="1"/><path d="M9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3"/>` },
  mail: { line: 1.7, paths: html`<rect x="2.5" y="5" width="19" height="14" rx="3"/><path d="m3 7 9 6 9-6"/>` },
  play: { line: 1.8, paths: html`<path d="M6.5 4.8q0-1.6 1.5-.7l11 7q1.4.9 0 1.8l-11 7q-1.5.9-1.5-.7Z"/>` },
  pause: { line: 2.4, paths: html`<path d="M8 5v14M16 5v14"/>` },
  task: { line: 1.7, paths: html`<path d="M13.5 2 4 14h7l-.5 8L20 10h-7Z"/>` },
  activity: { line: 1.7, paths: html`<path d="M2 12h5l3-9 4 18 3-9h5"/>` },
  usage: { line: 1.65, paths: html`<path d="M5 18V12M9.7 18V6M14.3 18V10M19 18V4" />` },
  sidebar: { line: 1.2, paths: html`<rect x="3.95" y="5.85" width="16.1" height="12.25" rx="2.7" /><path d="M9.5 5.9V18.1" /><path stroke-width=".8" d="M6 8.75H7.6M6 10.65H7.6M6 12.55H7.6" />` },
  history: { line: 1.65, paths: html`<path d="M3.5 10a8.6 8.6 0 1 1 .8 6M3.5 5.5V10H8M12 7.5V12l3.5 2" />` },
  trash: { line: 1.6, paths: html`<path d="M4 6.5h16M9 6.5V4h6v2.5M6 6.5l.8 12a2 2 0 0 0 2 1.8h6.4a2 2 0 0 0 2-1.8l.8-12M10 10v7m4-7v7" />` },
  compose: { line: 1.2, paths: html`<path stroke-linecap="butt" d="M15.4 7.45H9.5A3.4 3.4 0 0 0 6.1 10.85V15.8A3.4 3.4 0 0 0 9.5 19.2H14.5A3.4 3.4 0 0 0 17.9 15.8V9.9" /><path class="fill" d="M10.25 15.1L10.95 13.5L17.7 6.7L18.7 7.65L11.9 14.45ZM18.3 6.05L18.75 5.6A.7 .7 0 0 1 19.8 6.6L19.3 7.05Z" />` },
  gear: { line: 1.25, paths: html`<circle cx="12" cy="12" r="2.15" /><path d="M10.75 4.76L13.25 4.76L14.01 7.15L16.24 5.99L18.01 7.76L16.85 9.99L19.24 10.75L19.24 13.25L16.85 14.01L18.01 16.24L16.24 18.01L14.01 16.85L13.25 19.24L10.75 19.24L9.99 16.85L7.76 18.01L5.99 16.24L7.15 14.01L4.76 13.25L4.76 10.75L7.15 9.99L5.99 7.76L7.76 5.99L9.99 7.15Z" />` },
  down: { line: 1.9, paths: html`<path d="M6.4 9.2L12 14.9L17.6 9.2" />` },
  chevron: { line: 1.8, paths: html`<path d="m9.5 6 6 6-6 6" />` },
  next: { line: 1.8, paths: html`<path d="M4.5 12h15m-6-6 6 6-6 6" />` },
  updown: { line: 2.5, paths: html`<path d="M7.4 9.4L12 4.8L16.6 9.4M7.4 14.6L12 19.2L16.6 14.6" />` },
  phone: { paths: html`<path class="fill" d="M7.4 4.95C7.8 4.95 8.1 5.15 8.35 5.5L9.9 7.75C10.25 8.25 10.25 8.7 9.95 9.2L9.2 10.5C9.05 10.75 9.1 10.95 9.25 11.2C10.2 12.7 11.3 13.8 12.8 14.7C13.05 14.85 13.25 14.85 13.5 14.75L14.9 14C15.4 13.7 15.75 13.75 16.25 14.1L18.4 15.6C18.9 15.9 19.05 16.2 19.05 16.6C18.95 17.8 17.4 19 15.9 19C10.9 19 4.95 13 4.95 8C4.95 6.5 6.2 5 7.4 4.95Z" />` },
  hangUp: { paths: html`<path class="fill" d="M12 8.8C17.2 8.8 20.8 10.8 20.8 13.5C20.8 14.7 20.3 15.3 19.5 15.2L16.9 14.8C16.3 14.7 16 14.35 15.85 13.8L15.4 12.2C15.3 11.9 15.15 11.75 14.85 11.7C13 11.4 11 11.4 9.15 11.7C8.85 11.75 8.7 11.9 8.6 12.2L8.15 13.8C8 14.35 7.7 14.7 7.1 14.8L4.5 15.2C3.7 15.3 3.2 14.7 3.2 13.5C3.2 10.8 6.8 8.8 12 8.8Z" />` },
  mic: { line: 1.35, paths: html`<rect x="9.87" y="4.62" width="4.26" height="9.2" rx="2.13" />${stand}` },
  micOn: { line: 1.35, paths: html`<rect class="fill" x="9.42" y="4" width="5.16" height="10.35" rx="2.58" />${stand}` },
  micOff: { line: 1.35, paths: html`${gap}<g mask="url(#gap)"><rect x="9.87" y="4.62" width="4.26" height="9.2" rx="2.13" />${stand}</g><path stroke-width="1.15" d="M6.2 5.65L18.05 17.45" />` },
  muted: { line: 1.5, paths: html`${gap}<g mask="url(#gap)"><rect class="fill" x="9.33" y="3.95" width="5.34" height="10.5" rx="2.67" />${stand}</g><path stroke-width="1.15" d="M6.2 5.4L18.2 17.45" />` },
  voice: { line: 2, paths: html`<path d="M6 10V14M9 7.5V16.5M12 5.5V18.5M15 8.5V15.5M18 10.5V13.5" />` },
  up: { line: 1.55, paths: html`<path d="M12 18.1V5.9M7.1 10.75L12 5.85L16.9 10.75" />` },
  stop: { paths: html`<rect class="fill" x="5.82" y="5.82" width="12.36" height="12.36" rx="1.9" />` },
  clip: { line: 1.25, paths: html`<path d="M17.4 12.7L11.9 18.15A3.75 3.75 0 0 1 6.6 12.85L14.3 5.25A2.45 2.45 0 0 1 17.8 8.7L10.3 16.2A1.25 1.25 0 0 1 8.5 14.4L13.65 9.35" />` },
  note: { line: 1.3, paths: html`<path d="M5.8 6.9C5.7 10.5 7 12.2 9.9 12.2H18.3M13.25 7.3L18.3 12.2L13.25 17.2" />` },
  cross: { line: 1.6, paths: html`<path d="M6.9 6.9L17.1 17.1M17.1 6.9L6.9 17.1" />` },
  check: { line: 1.65, paths: html`<path d="M6.4 12.5L10.45 17.35L17.5 6.6" />` },
  rounds: { line: 1.6, paths: html`<circle cx="12" cy="12" r="8" /><path d="M12 7.5V12l3.5 2" />` },
  rules: { line: 1.4, paths: html`<path d="M9.6 7.2H18.6M9.6 12H18.6M9.6 16.8H15.6" /><g class="fill"><circle cx="5.9" cy="7.2" r="1.05" /><circle cx="5.9" cy="12" r="1.05" /><circle cx="5.9" cy="16.8" r="1.05" /></g>` },
  copy: { line: 1.4, paths: html`<rect x="9.2" y="9.2" width="9.9" height="9.9" rx="2.2" /><path d="M14.8 6.6A2 2 0 0 0 12.9 4.9H7.1A2.2 2.2 0 0 0 4.9 7.1V12.9A2 2 0 0 0 6.6 14.8" />` },
  plus: { line: 1.3, paths: html`<path d="M6.6 12H17.4M12 6.6V17.4" />` },
  newGroup: { line: 1.2, paths: html`<path d="M11 18H6.9A2.6 2.6 0 0 1 4.3 15.4V8.4A2.4 2.4 0 0 1 6.7 6H9.3L11.3 8.2H17.1A2.6 2.6 0 0 1 19.7 10.8V11.6M16.8 14.2V20.2M13.8 17.2H19.8" />` },
  team: { line: 1.5, paths: html`<circle cx="9.3" cy="8.7" r="2.9" /><path d="M3.9 18.2C3.9 15.1 6.1 13.7 9.3 13.7S14.7 15.1 14.7 18.2M15.2 6A2.9 2.9 0 0 1 15.2 11.4M17.2 14.3C19.1 14.9 20.2 16.1 20.2 18.2" />` },
  photo: { line: 1.2, paths: html`<rect x="4" y="5.85" width="16" height="12.3" rx="2" /><circle class="fill" cx="8.8" cy="10.3" r="1.7" /><path class="fill" d="M4.5 15.7L6.9 13.6Q7.7 13 8.5 13.6L10 14.9L13.4 11.9Q14.4 11.2 15.4 11.9L19.5 15.7V18H4.5Z" />` },
  dots: { paths: html`<g class="fill"><circle cx="6.55" cy="12" r="1.4" /><circle cx="12" cy="12" r="1.4" /><circle cx="17.45" cy="12" r="1.4" /></g>` },
  warning: { line: 1.25, paths: html`<circle cx="12" cy="12" r="6.85" /><path d="M12 8.9V12.7" /><circle class="fill" cx="12" cy="14.95" r=".8" />` },
  // The marks on these two are in the color --mark.
  dismiss: { line: 1.2, paths: html`<circle class="fill" cx="12" cy="12" r="7.45" /><path class="mark" d="M9.4 9.4L14.6 14.6M14.6 9.4L9.4 14.6" />` },
  done: { line: 1.2, paths: html`<circle class="fill" cx="12" cy="12" r="7.45" /><path class="mark" d="M9.1 12.5L11.1 14.9L14.8 9.4" />` },
  chat: { line: 1.4, paths: html`<path d="M11.9 16.6H16.6A2.9 2.9 0 0 0 19.5 13.7V8.3A2.9 2.9 0 0 0 16.6 5.4H7.4A2.9 2.9 0 0 0 4.5 8.3V13.7A2.9 2.9 0 0 0 7.4 16.6H8.3V19.4Z" /><g class="fill"><circle cx="8.45" cy="10.95" r="1.1" /><circle cx="12" cy="10.95" r="1.1" /><circle cx="15.55" cy="10.95" r="1.1" /></g>` },
  // For Windows, which has no buttons of its own on our windows.
  minimize: { line: 1, paths: html`<path d="M7 12H17" />` },
  maximize: { line: 1, paths: html`<rect x="7.5" y="7.5" width="9" height="9" rx="1.2" />` },
  restore: { line: 1, paths: html`<rect x="7" y="9.5" width="7.5" height="7.5" rx="1.2" /><path d="M9.6 7.4A1.6 1.6 0 0 1 10.6 7H15A2 2 0 0 1 17 9V13.4A1.6 1.6 0 0 1 16.6 14.4" />` },
  close: { line: 1, paths: html`<path d="M7.5 7.5L16.5 16.5M16.5 7.5L7.5 16.5" />` },
};

/** An icon for text of this size, in the color of the text. */
export const Icon = ({ name, size, line = shapes[name].line }) =>
  html`<svg class="icon" data-icon=${name} width=${size * 1.6} height=${size * 1.6} viewBox="0 0 24 24" stroke-width=${line} aria-hidden="true">${shapes[name].paths}</svg>`;
