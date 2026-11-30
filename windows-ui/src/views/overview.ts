import { colorForKey, esc, fmtAgentLabel, fmtInt, fmtTime, fmtTokens, fmtUsd } from "../format";
import { Locale, t } from "../i18n";
import { DashboardProjection } from "../types";

function hostStateLabel(locale: Locale, state: string): string {
  switch (state) {
    case "fresh":
      return t(locale, "stateFresh");
    case "stale":
      return t(locale, "stateStale");
    case "never_collected":
      return t(locale, "stateNever");
    case "configuration_changed":
      return t(locale, "stateChanged");
    default:
      return state;
  }
}

export function renderOverview(proj: DashboardProjection, locale: Locale): string {
  const ov = proj.overview;
  const pricedPct =
    ov.cost.total_tokens > 0
      ? Math.round((ov.cost.priced_tokens / ov.cost.total_tokens) * 100)
      : 100;

  const costMeta =
    ov.cost.usd === null
      ? t(locale, "unpriced")
      : ov.cost.complete
        ? `v${esc(ov.cost.version)}`
        : `${pricedPct}% ${t(locale, "pricedCoverage")}`;

  const msgMeta = ov.messages.complete ? t(locale, "complete") : t(locale, "partial");

  const tok = ov.tokens;
  const denom = Math.max(ov.total_tokens, 1);
  const buckets = [
    { label: t(locale, "cacheRead"), val: tok.cache_read, color: "#4f8cff" },
    { label: t(locale, "input"), val: tok.input, color: "#22c55e" },
    { label: t(locale, "output"), val: tok.output, color: "#f59e0b" },
    { label: t(locale, "reasoning"), val: tok.reasoning, color: "#a855f7" },
    { label: t(locale, "cacheWrite"), val: tok.cache_write, color: "#14b8a6" },
  ];

  const stackedSegments = buckets
    .filter((b) => b.val > 0)
    .map(
      (b) =>
        `<div class="seg" style="width:${Math.max((b.val / denom) * 100, 0.5)}%;background:${b.color}" title="${esc(b.label)}: ${fmtTokens(b.val)}"></div>`
    )
    .join("");

  const legend = buckets
    .map(
      (b) =>
        `<div class="legend-item"><span class="dot" style="background:${b.color}"></span><span class="legend-label">${esc(b.label)}</span><span class="legend-val">${fmtTokens(b.val)}</span></div>`
    )
    .join("");

  const recentDays = proj.daily.slice(-21);
  const maxDay = Math.max(...recentDays.map((d) => d.total_tokens), 1);
  const sparkBars = recentDays
    .map((d) => {
      const h = Math.max((d.total_tokens / maxDay) * 100, d.total_tokens > 0 ? 4 : 0);
      return `<div class="bar-col" title="${esc(d.day)} · ${fmtTokens(d.total_tokens)} · ${fmtUsd(d.estimated_usd)}"><div class="bar-fill" style="height:${h}%"></div></div>`;
    })
    .join("");

  const hostsHtml =
    proj.hosts.length > 1 || proj.mode === "fleet"
      ? `<section class="card">
          <div class="card-head"><span>${esc(t(locale, "hostsStatus"))}</span><span class="muted">${proj.hosts.length}</span></div>
          <div class="host-list">
            ${proj.hosts
              .map((h) => {
                const cls =
                  h.state === "fresh"
                    ? "ok"
                    : h.state === "stale"
                      ? "warn"
                      : "err";
                const errText = h.error
                  ? ` · ${esc(h.error)}${h.failed_source_id ? ` (${esc(h.failed_source_id)})` : ""}`
                  : "";
                return `<div class="host-row">
                  <div class="host-left">
                    <span class="status-dot ${cls}"></span>
                    <span class="host-name">${esc(h.host_id)}</span>
                    <span class="badge ${cls}">${esc(hostStateLabel(locale, h.state))}${errText}</span>
                  </div>
                  <div class="host-right">
                    <span class="mono">${fmtTokens(h.total_tokens)}</span>
                    <span class="muted small">${fmtTime(h.last_success_at)}</span>
                  </div>
                </div>`;
              })
              .join("")}
          </div>
        </section>`
      : "";

  const topModels = proj.models
    .slice(0, 5)
    .map(
      (m) => `<div class="rank-row">
        <div class="rank-top">
          <span class="rank-name"><span class="dot" style="background:${colorForKey(m.model)}"></span>${esc(m.model)}</span>
          <span class="mono">${fmtTokens(m.total_tokens)} <span class="muted">${m.estimated_usd !== null ? fmtUsd(m.estimated_usd) : t(locale, "unpriced")}</span></span>
        </div>
        <div class="progress-track"><div class="progress-fill" style="width:${Math.min(m.share_pct, 100)}%;background:${colorForKey(m.model)}"></div></div>
      </div>`
    )
    .join("");

  const unalloc =
    ov.unallocated_tokens > 0
      ? `<div class="notice">${esc(t(locale, "unallocatedNotice"))} <strong>${fmtTokens(ov.unallocated_tokens)}</strong></div>`
      : "";

  return `
    <div class="kpi-grid">
      <div class="kpi-card">
        <div class="kpi-label">${esc(t(locale, "totalTokens"))}</div>
        <div class="kpi-value">${fmtTokens(ov.total_tokens)}</div>
        <div class="kpi-sub">${proj.coverage_complete ? esc(t(locale, "complete")) : esc(t(locale, "partial"))}</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">${esc(t(locale, "estCost"))}</div>
        <div class="kpi-value">${fmtUsd(ov.cost.usd)}</div>
        <div class="kpi-sub">${costMeta}</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">${esc(t(locale, "messages"))}</div>
        <div class="kpi-value">${fmtInt(ov.messages.known)}</div>
        <div class="kpi-sub">${esc(msgMeta)}</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">${esc(t(locale, "activeDays"))}</div>
        <div class="kpi-value">${ov.active_days}</div>
        <div class="kpi-sub">${proj.first_day && proj.last_day ? `${esc(proj.first_day.slice(5))} → ${esc(proj.last_day.slice(5))}` : "—"}</div>
      </div>
    </div>
    ${unalloc}
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "tokenBreakdown"))}</span><span class="muted small">${esc(t(locale, "catalogNote"))}</span></div>
      <div class="stacked-bar">${stackedSegments}</div>
      <div class="legend-grid">${legend}</div>
    </section>
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "recentDaily"))}</span><span class="muted small">${recentDays.length}d</span></div>
      <div class="mini-chart">${sparkBars || `<div class="muted small">—</div>`}</div>
    </section>
    ${hostsHtml}
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "topModels"))}</span><span class="muted small">${proj.models.length}</span></div>
      <div class="rank-list">${topModels || `<div class="muted small">—</div>`}</div>
    </section>
    <section class="card">
      <div class="card-head"><span>${esc(t(locale, "topAgents"))}</span></div>
      <div class="agent-chips">
        ${proj.agents
          .map(
            (a) => `<div class="agent-chip">
              <span class="dot" style="background:${colorForKey(a.agent)}"></span>
              <span>${esc(fmtAgentLabel(a.agent))}</span>
              <span class="mono">${fmtTokens(a.total_tokens)}</span>
              <span class="muted small">${a.share_pct.toFixed(0)}%</span>
            </div>`
          )
          .join("")}
      </div>
    </section>
  `;
}
