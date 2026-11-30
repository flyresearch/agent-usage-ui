import { esc, fmtInt, fmtTokens, fmtUsd } from "../format";
import { Locale, t } from "../i18n";
import { DashboardProjection } from "../types";

export function renderDaily(proj: DashboardProjection, locale: Locale): string {
  const days = proj.daily;
  const chartDays = days.slice(-30);
  const maxVal = Math.max(...chartDays.map((d) => d.total_tokens), 1);

  const bars = chartDays
    .map((d) => {
      const h = Math.max((d.total_tokens / maxVal) * 100, d.total_tokens > 0 ? 4 : 0);
      return `<div class="bar-col" title="${esc(d.day)} · ${fmtTokens(d.total_tokens)} · ${fmtUsd(d.estimated_usd)}">
        <div class="bar-fill" style="height:${h}%"></div>
      </div>`;
    })
    .join("");

  const rows = [...days]
    .reverse()
    .map(
      (d) => `<tr>
        <td class="mono">${esc(d.day)}</td>
        <td class="num mono">${fmtTokens(d.total_tokens)}</td>
        <td class="num mono">${fmtInt(d.messages.known)}${d.messages.complete ? "" : "*"}</td>
        <td class="num mono">${d.estimated_usd !== null ? fmtUsd(d.estimated_usd) : "—"}</td>
      </tr>`
    )
    .join("");

  return `
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "recentDaily"))}</span><span class="muted small">${chartDays.length}d</span></div>
      <div class="mini-chart tall">${bars || `<div class="muted small">—</div>`}</div>
    </section>
    <section class="card table-card">
      <table class="data-table">
        <thead>
          <tr>
            <th>${esc(t(locale, "colDay"))}</th>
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
