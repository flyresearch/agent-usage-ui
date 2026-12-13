import { esc, fmtInt, fmtTokens, fmtUsd } from "../format";
import { Locale, t } from "../i18n";
import { DashboardProjection } from "../types";

export function renderHourly(proj: DashboardProjection, locale: Locale): string {
  const maxVal = Math.max(...proj.hourly.map((h) => h.total_tokens), 1);

  const bars = proj.hourly
    .map((h) => {
      const pct = Math.max((h.total_tokens / maxVal) * 100, h.total_tokens > 0 ? 4 : 0);
      const label = `${String(h.hour).padStart(2, "0")}:00`;
      return `<div class="bar-col" title="${label} · ${fmtTokens(h.total_tokens)} · ${fmtUsd(h.estimated_usd)}">
        <div class="bar-fill accent2" style="height:${pct}%"></div>
        ${h.hour % 6 === 0 ? `<span class="bar-tick">${h.hour}</span>` : `<span class="bar-tick"></span>`}
      </div>`;
    })
    .join("");

  const notice =
    proj.overview.unallocated_hour_tokens > 0
      ? `<div class="notice">${esc(t(locale, "unallocatedHourNotice"))} <strong>${fmtTokens(proj.overview.unallocated_hour_tokens)}</strong></div>`
      : "";

  const rows = proj.hourly
    .filter((h) => h.total_tokens > 0)
    .map(
      (h) => `<tr>
        <td class="mono">${String(h.hour).padStart(2, "0")}:00 – ${String(h.hour).padStart(2, "0")}:59</td>
        <td class="num mono">${fmtTokens(h.total_tokens)}</td>
        <td class="num mono">${fmtInt(h.messages.known)}</td>
        <td class="num mono">${h.estimated_usd !== null ? fmtUsd(h.estimated_usd) : "—"}</td>
      </tr>`
    )
    .join("");

  return `
    ${notice}
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "tabHourly"))} (00–23)</span></div>
      <div class="mini-chart tall with-ticks">${bars}</div>
    </section>
    <section class="card table-card">
      <table class="data-table">
        <thead>
          <tr>
            <th>${esc(t(locale, "colHour"))}</th>
            <th class="num">${esc(t(locale, "colTokens"))}</th>
            <th class="num">${esc(t(locale, "colMsgs"))}</th>
            <th class="num">${esc(t(locale, "colCost"))}</th>
          </tr>
        </thead>
        <tbody>${rows || `<tr><td colspan="4" class="muted">—</td></tr>`}</tbody>
      </table>
    </section>
  `;
}
