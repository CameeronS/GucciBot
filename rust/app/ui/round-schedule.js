import { html } from "./preact.js";
import { Icon } from "./icons.js";
import { Glide } from "./parts.js";
import { SearchChoice } from "./search-choice.js";

const units = { minute: 1, hour: 60, day: 1440 };
const kinds = { daily: "Daily", hourly: "Hourly", weekly: "Weekly", interval: "Interval" };
const two = (n) => String(n).padStart(2, "0");
const option = (n) => ({ value: String(n), label: two(n) });
const hours = Array.from({ length: 12 }, (_, i) => option(i + 1));
const minutes = Array.from({ length: 60 }, (_, i) => option(i));
const weekdays = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
  .map((value) => ({ value, label: value }));
const unitOf = (n) => n % 1440 === 0 ? "day" : n % 60 === 0 ? "hour" : "minute";
const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone.replaceAll("_", " ");

function clock(round) {
  return round.schedule ?? (round.weekday && { kind: "weekly", weekday: round.weekday, hour: 9, minute: 0 });
}

export function scheduleDraft(round) {
  const saved = round && clock(round);
  const duration = saved ? 60 : round?.minutes ?? 60;
  const unit = unitOf(duration);
  return { kind: round ? "interval" : "daily", hour: 9, minute: 0, weekday: "Monday",
    unit, amount: String(duration / units[unit]), ...saved };
}

export function timing({ kind, hour, minute, weekday, amount, unit }) {
  switch (kind) {
    case "hourly": return { minutes: 60, schedule: { kind, minute } };
    case "daily": return { minutes: 1440, schedule: { kind, hour, minute } };
    case "weekly": return { minutes: 10080, schedule: { kind, weekday, hour, minute } };
    case "interval": {
      const duration = Number(amount) * units[unit];
      if (!Number.isInteger(Number(amount)) || duration < 1 || duration > 10080) return null;
      return { minutes: duration, schedule: null };
    }
  }
}

export function cadence(round) {
  const schedule = clock(round);
  if (!schedule) {
    const unit = unitOf(round.minutes), count = round.minutes / units[unit];
    return count === 1 ? `Every ${unit}` : `Every ${count} ${unit}s`;
  }
  const { kind, hour, minute, weekday } = schedule;
  if (kind === "hourly") return minute ? `Every hour at :${two(minute)}` : "Every hour on the hour";
  return `${kind === "weekly" ? weekday : "Daily"} at ${hour % 12 || 12}:${two(minute)} ${hour < 12 ? "AM" : "PM"}`;
}

export function Schedule({ draft, value, onChange }) {
  const { kind, hour, minute, weekday, unit, amount } = draft;
  const change = (patch) => onChange({ ...draft, ...patch });
  const interval = kind === "interval";
  const pm = hour >= 12;
  const minutePicker = html`<${SearchChoice} label="Minute" value=${String(minute)} items=${minutes}
    onChange=${(v) => change({ minute: Number(v) })} />`;
  return html`<div class="round-interval">
    <div class="schedule-label">When to run ${!interval && html`<span>${timeZone}</span>`}</div>
    <div class="segments frequency" role="radiogroup" aria-label="Frequency">
      ${Object.entries(kinds).map(([id, label]) => html`<label key=${id}>
        <input type="radio" name="frequency" value=${id} checked=${kind === id} onChange=${() => change({ kind: id })} />
        <span>${label}</span>
      </label>`)}
      <${Glide} to=":checked + span" />
    </div>
    <div class="clock-row">
      <div class="clock-mark"><${Icon} name="rounds" size=${14} line=${2} /></div>
      ${interval ? html`
        <label for="round-count">Repeat every</label>
        <input id="round-count" type="number" value=${amount} min="1" max=${10080 / units[unit]} required
          onInput=${(event) => change({ amount: event.target.value })} />
        <span class="round-choice"><select aria-label="Interval unit" value=${unit} onChange=${(event) => change({ unit: event.target.value })}>
          ${Object.keys(units).map((u) => html`<option value=${u}>${Number(amount) === 1 ? u : u + "s"}</option>`)}
        </select><${Icon} name="down" size=${10} /></span>`
      : kind === "hourly" ? html`Every hour at minute ${minutePicker}`
      : html`
        ${kind === "weekly" ? html`<${SearchChoice} label="Weekday" value=${weekday} items=${weekdays} onChange=${(weekday) => change({ weekday })} /> at` : "Every day at"}
        <div class="clock-time">
          <${SearchChoice} label="Hour" value=${String(hour % 12 || 12)} items=${hours}
            onChange=${(v) => change({ hour: Number(v) % 12 + (pm ? 12 : 0) })} />
          : ${minutePicker}
          <div class="segments" role="radiogroup" aria-label="Time of day">
            ${["AM", "PM"].map((period, i) => html`<label>
              <input type="radio" name="period" checked=${i === Number(pm)} onChange=${() => change({ hour: hour % 12 + i * 12 })} />
              <span>${period}</span>
            </label>`)}
          </div>
        </div>`}
    </div>
    <small role="status" class=${!value ? "round-error" : ""}>${!value ? "Choose a whole number from one minute to seven days."
      : interval && value.minutes < 1440 ? `Up to ${Math.ceil(1440 / value.minutes).toLocaleString()} runs per day`
      : cadence(value)}</small>
  </div>`;
}
