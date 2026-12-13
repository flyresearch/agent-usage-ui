import { colorForKey, esc, fmtInt, fmtTokens, fmtUsd } from "../format";
import { Locale, t } from "../i18n";
import { DashboardProjection } from "../types";

export function renderModels(proj: DashboardProjection, locale: Locale): string {
  if (proj.models.length === 0) {
    return `<section class="card"><div class="muted">—</div></section>`;
  }

  return proj.models
    .map((m) => {
      const color = colorForKey(m.model);
      const costText =
        m.estimated_usd !== null
          ? `${fmtUsd(m.estimated_usd)}${m.priced ? "" : "*"}`
          : t(locale, "unpriced");
      const notes = [];
      if (m.reference_model) notes.push(t(locale, "priceReference") + " " + m.reference_model);
      if (m.missing_rate === "model") notes.push(t(locale, "missingModel") + " " + m.model);
      if (m.missing_rate === "cache_write") notes.push(t(locale, "missingCacheWrite"));
      return `<section class="card model-card">
        <div class="rank-top">
          <span class="rank-name"><span class="dot" style="background:${color}"></span><strong>${esc(m.model)}</strong></span>
          <span class="mono">${fmtTokens(m.total_tokens)} <span class="muted">(${m.share_pct.toFixed(1)}%)</span></span>
        </div>
        <div class="progress-track"><div class="progress-fill" style="width:${Math.min(m.share_pct, 100)}%;background:${color}"></div></div>
        <div class="model-meta">
          <span>${esc(t(locale, "colCost"))}: <strong>${esc(costText)}</strong> ${esc(notes.join(" · "))}</span>
          <span>${esc(t(locale, "colMsgs"))}: <strong>${fmtInt(m.messages.known)}</strong></span>
        </div>
        <div class="bucket-mini">
          <span>In ${fmtTokens(m.tokens.input)}</span>
          <span>CR ${fmtTokens(m.tokens.cache_read)}</span>
          <span>CW ${fmtTokens(m.tokens.cache_write)}</span>
          <span>Out ${fmtTokens(m.tokens.output)}</span>
          <span>Reas ${fmtTokens(m.tokens.reasoning)}</span>
        </div>
      </section>`;
    })
    .join("");
}
