import { html, useEffect, useState } from "./preact.js";
import { usage } from "./app.js";
import { Icon } from "./icons.js";
import { Dialog } from "./parts.js";

const time = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });

function percent(used) {
  if (used > 0 && used < 0.1) return "<0.1%";
  if (used > 99.9 && used < 100) return ">99.9%";
  return `${number.format(used)}%`;
}

function duration(minutes) {
  if (minutes % 1440 === 0) return `${minutes / 1440}d`;
  if (minutes % 60 === 0) return `${minutes / 60}h`;
  return `${minutes} min`;
}

/** The bots also hear about a limit from 90% on. */
const left = (used) => used >= 100 ? "none" : used >= 90 ? "little" : null;

function Limit({ label, usedPercent, windowDurationMins, resetsAt }) {
  const reset = resetsAt && new Date(resetsAt);
  if (reset && reset <= Date.now()) return html`<div class="usage-line">${label}<small>Expired ${time.format(reset)}</small></div>`;
  return html`<div data-left=${left(usedPercent)}>
    <div class="usage-line">${label}<span title=${`${usedPercent}%`}>${percent(usedPercent)} used</span></div>
    <div class="usage-track"><div style=${{ "--used": `${Math.min(100, usedPercent)}%` }} /></div>
    <small>${windowDurationMins > 0 && `${duration(windowDurationMins)} · `}${reset ? `Resets ${time.format(reset)}` : "Reset time unavailable"}</small>
  </div>`;
}

export function Usage({ direct, onClose }) {
  const [reports, setReports] = useState(null), [busy, setBusy] = useState(true), [shown, show] = useState(false), [why, setWhy] = useState("");
  async function refresh() {
    setBusy(true);
    try {
      setReports(await usage());
    } catch (reason) {
      setWhy(typeof reason === "string" ? reason : "Couldn’t read T3 Code usage.");
      setReports(null);
    } finally {
      setBusy(false);
    }
  }
  // With the reports in it already, unless they take long, so it doesn't grow right after it appears.
  useEffect(() => {
    const timer = setTimeout(() => show(true), 200);
    refresh().then(() => show(true));
    return () => clearTimeout(timer);
  }, []);
  if (!shown) return null;
  const empty = !reports ? busy ? "Reading usage…" : why
    : "No reports found. Open T3 Code to check provider usage.";
  return html`<${Dialog} label="Usage" onClose=${onClose} onKeyDown=${(event) => event.stopPropagation()}>
    <div class="usage">
      <div class="usage-head">
        <div class="usage-line">
          <h2>Usage</h2>
          <button class="push" disabled=${busy} onClick=${refresh} title="Read the latest reports saved by T3 Code"><${Icon} name="refresh" size=${10.5} />Refresh</button>
          <button class="push default" onClick=${onClose}>Done</button>
        </div>
        <small>Plan limits saved by T3 Code on this computer. Exact message counts aren’t available.${direct && " Bots running directly may use a different account."}</small>
      </div>
      <div class="usage-list" tabindex="0" aria-live="polite" aria-busy=${busy}>
        ${reports?.length ? reports.map(({ name, instanceId, checkedAt, note, windows }) => html`
          <section key=${instanceId}>
            <div class="usage-line">
              <strong>${name}${instanceId !== name && reports.some((r) => r.name === name && r.instanceId !== instanceId) && ` · ${instanceId}`}</strong>
              <small>${checkedAt ? `Checked ${time.format(new Date(checkedAt))}` : "Check time unavailable"}</small>
            </div>
            ${note && html`<small>${note}</small>`}
            ${windows.map((limit) => html`<${Limit} ...${limit} />`)}
          </section>`) : html`<p><${Icon} name="usage" size=${18} />${empty}</p>`}
      </div>
    </div>
  </${Dialog}>`;
}
