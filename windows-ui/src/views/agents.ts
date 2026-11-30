import { colorForKey, esc, fmtAgentLabel, fmtInt, fmtTokens, fmtUsd } from "../format";
import { Locale, t } from "../i18n";
import { DashboardProjection } from "../types";

function roleLabel(locale: Locale, role: string): string {
  if (role === "main") return t(locale, "roleMain");
  if (role === "subagent") return t(locale, "roleSubagent");
  return t(locale, "roleUnknown");
}

export function renderAgents(proj: DashboardProjection, locale: Locale): string {
  const agentsHtml = proj.agents
    .map((a) => {
      const color = colorForKey(a.agent);
      const subRoles = a.roles
        .map(
          (r) =>
            `<span class="role-pill">${esc(roleLabel(locale, r.role))}: ${fmtTokens(r.total_tokens)} (${r.share_pct.toFixed(0)}%)</span>`
        )
        .join("");
      return `<div class="rank-row">
        <div class="rank-top">
          <span class="rank-name"><span class="dot" style="background:${color}"></span><strong>${esc(fmtAgentLabel(a.agent))}</strong></span>
          <span class="mono">${fmtTokens(a.total_tokens)} · ${a.estimated_usd !== null ? fmtUsd(a.estimated_usd) : "—"}</span>
        </div>
        <div class="progress-track"><div class="progress-fill" style="width:${Math.min(a.share_pct, 100)}%;background:${color}"></div></div>
        <div class="role-pills">${subRoles}</div>
      </div>`;
    })
    .join("");

  const rolesHtml = proj.roles
    .map(
      (r) => `<div class="rank-row">
        <div class="rank-top">
          <span>${esc(roleLabel(locale, r.role))}</span>
          <span class="mono">${fmtTokens(r.total_tokens)} (${r.share_pct.toFixed(1)}%) · ${fmtInt(r.messages.known)} msgs</span>
        </div>
        <div class="progress-track"><div class="progress-fill" style="width:${Math.min(r.share_pct, 100)}%"></div></div>
      </div>`
    )
    .join("");

  const sourcesRows = proj.sources
    .map(
      (s) => `<tr>
        <td>${proj.hosts.length > 1 ? `<span class="muted">${esc(s.host_id)}/</span>` : ""}${esc(s.source_id)}</td>
        <td><span class="badge ${s.status === "ok" ? "ok" : s.status === "empty" ? "" : "warn"}">${esc(s.status)}</span></td>
        <td class="num mono">${fmtInt(s.files)}</td>
        <td class="num mono">${fmtInt(s.cache_hits)}</td>
        <td class="num mono">${fmtInt(s.warning_count)}</td>
      </tr>`
    )
    .join("");

  return `
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "topAgents"))}</span></div>
      <div class="rank-list">${agentsHtml || `<div class="muted small">—</div>`}</div>
    </section>
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "rolesBreakdown"))}</span></div>
      <div class="rank-list">${rolesHtml || `<div class="muted small">—</div>`}</div>
    </section>
    <section class="card table-card">
      <div class="card-head" style="padding:10px 12px 6px"><span>${esc(t(locale, "sourcesDiag"))}</span></div>
      <table class="data-table">
        <thead>
          <tr>
            <th>${esc(t(locale, "colSource"))}</th>
            <th>${esc(t(locale, "colStatus"))}</th>
            <th class="num">${esc(t(locale, "colFiles"))}</th>
            <th class="num">${esc(t(locale, "colCacheHits"))}</th>
            <th class="num">${esc(t(locale, "colWarnings"))}</th>
          </tr>
        </thead>
        <tbody>${sourcesRows || `<tr><td colspan="5" class="muted">—</td></tr>`}</tbody>
      </table>
    </section>
  `;
}
