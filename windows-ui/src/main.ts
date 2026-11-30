import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { computePresetStartDay, esc, fmtAgentLabel, fmtTime } from "./format";
import { resolveLocale, t } from "./i18n";
import { AppSettings, AppStatePayload, DatePreset, FilterParams, TabId } from "./types";
import { renderAgents } from "./views/agents";
import { renderDaily } from "./views/daily";
import { renderHourly } from "./views/hourly";
import { renderModels } from "./views/models";
import { renderOverview } from "./views/overview";
import { renderSettings } from "./views/settings";

let currentState: AppStatePayload | null = null;
let activeTab: TabId = "overview";
let selectedHost: string | null = null;
let selectedAgent: string | null = null;
let selectedPreset: DatePreset = "30d";
let settingsSavedNotice = false;
let discoverOutput: string | null = null;

function buildFilter(anchorLastDay?: string | null): FilterParams {
  const lastDay = anchorLastDay !== undefined ? anchorLastDay : (currentState?.projection?.last_day ?? null);
  const startDay = computePresetStartDay(lastDay, selectedPreset);
  return {
    host_id: selectedHost,
    agent: selectedAgent,
    model: null,
    start_day: startDay,
    end_day: null,
  };
}

function applyTheme(theme: string) {
  document.documentElement.setAttribute("data-theme", theme || "system");
}

function reconcileFilters(state: AppStatePayload, usedStartDay: string | null | undefined): boolean {
  const proj = state.projection;
  if (!proj) return false;
  let changed = false;
  if (selectedHost && !proj.available_hosts.includes(selectedHost)) {
    selectedHost = null;
    changed = true;
  }
  if (selectedAgent && !proj.available_agents.includes(selectedAgent)) {
    selectedAgent = null;
    changed = true;
  }
  const anchoredStart = computePresetStartDay(proj.last_day, selectedPreset);
  if (anchoredStart !== (usedStartDay ?? null)) {
    changed = true;
  }
  return changed;
}

async function fetchState(allowReconcile = true) {
  try {
    const filter = buildFilter();
    const next = await invoke<AppStatePayload>("get_state", { filter });
    currentState = next;
    if (allowReconcile && reconcileFilters(next, filter.start_day)) {
      await fetchState(false);
      return;
    }
    applyTheme(currentState.settings.theme);
    render();
  } catch (err) {
    console.error("get_state failed", err);
  }
}

async function triggerRefresh() {
  if (!currentState) return;
  currentState = { ...currentState, refreshing: true };
  render();
  try {
    currentState = await invoke<AppStatePayload>("refresh_now", { filter: buildFilter() });
    applyTheme(currentState.settings.theme);
  } catch (err) {
    console.error("refresh_now failed", err);
  }
  render();
}

function render() {
  const root = document.getElementById("app");
  if (!root || !currentState) return;

  const { settings, refreshing, last_error, last_refresh_at, projection } = currentState;
  const locale = resolveLocale(settings.language);
  const modeBadge = settings.fleet_mode ? t(locale, "modeFleet") : t(locale, "modeLocal");

  const tabs: { id: TabId; label: string }[] = [
    { id: "overview", label: t(locale, "tabOverview") },
    { id: "daily", label: t(locale, "tabDaily") },
    { id: "hourly", label: t(locale, "tabHourly") },
    { id: "models", label: t(locale, "tabModels") },
    { id: "agents", label: t(locale, "tabAgents") },
    { id: "settings", label: t(locale, "tabSettings") },
  ];

  const showFilterBar = activeTab !== "settings" && projection !== null;
  const hostSelector =
    projection && (projection.available_hosts.length > 1 || projection.mode === "fleet")
      ? `<select id="filter-host" class="filter-select">
          <option value="">${esc(t(locale, "allHosts"))}</option>
          ${projection.available_hosts
            .map(
              (h) =>
                `<option value="${esc(h)}" ${selectedHost === h ? "selected" : ""}>${esc(h)}</option>`
            )
            .join("")}
        </select>`
      : "";

  const agentPills = projection
    ? `<div class="pill-group">
        <button class="pill ${selectedAgent === null ? "active" : ""}" data-agent="">${esc(t(locale, "allAgents"))}</button>
        ${projection.available_agents
          .map(
            (a) =>
              `<button class="pill ${selectedAgent === a ? "active" : ""}" data-agent="${esc(a)}">${esc(fmtAgentLabel(a))}</button>`
          )
          .join("")}
      </div>`
    : "";

  const presetPills = `
    <div class="pill-group right">
      ${(["7d", "30d", "90d", "all"] as DatePreset[])
        .map((p) => {
          const key = p === "7d" ? "range7d" : p === "30d" ? "range30d" : p === "90d" ? "range90d" : "rangeAll";
          return `<button class="pill ${selectedPreset === p ? "active" : ""}" data-preset="${p}">${esc(t(locale, key))}</button>`;
        })
        .join("")}
    </div>`;

  let bodyHtml = "";
  if (activeTab === "settings") {
    bodyHtml = renderSettings(settings, locale, settingsSavedNotice, discoverOutput);
  } else if (!projection || !projection.has_data) {
    bodyHtml = `<section class="card empty-state">
      <h3>${esc(t(locale, "noDataTitle"))}</h3>
      <p>${esc(t(locale, "noDataDesc"))}</p>
      <button id="btn-go-settings" class="btn primary">${esc(t(locale, "openSettings"))}</button>
    </section>`;
  } else if (activeTab === "overview") {
    bodyHtml = renderOverview(projection, locale);
  } else if (activeTab === "daily") {
    bodyHtml = renderDaily(projection, locale);
  } else if (activeTab === "hourly") {
    bodyHtml = renderHourly(projection, locale);
  } else if (activeTab === "models") {
    bodyHtml = renderModels(projection, locale);
  } else if (activeTab === "agents") {
    bodyHtml = renderAgents(projection, locale);
  }

  const errorBanner = last_error
    ? `<div class="error-banner"><strong>Error:</strong> ${esc(last_error)}</div>`
    : "";

  root.innerHTML = `
    <header class="titlebar" data-tauri-drag-region>
      <div class="titlebar-left" data-tauri-drag-region>
        <span class="app-title" data-tauri-drag-region>${esc(t(locale, "appTitle"))}</span>
        <span class="badge">${esc(modeBadge)}</span>
      </div>
      <div class="titlebar-actions">
        <button id="btn-refresh" class="icon-btn ${refreshing ? "spinning" : ""}" title="${esc(refreshing ? t(locale, "refreshing") : t(locale, "refresh"))}">↻</button>
        <button id="btn-pin" class="icon-btn ${settings.pin_window ? "active" : ""}" title="${esc(settings.pin_window ? t(locale, "unpin") : t(locale, "pin"))}">📌</button>
        <button id="btn-hide" class="icon-btn" title="${esc(t(locale, "hide"))}">✕</button>
      </div>
    </header>
    <nav class="tabs">
      ${tabs
        .map(
          (tb) =>
            `<button class="tab-btn ${activeTab === tb.id ? "active" : ""}" data-tab="${tb.id}">${esc(tb.label)}</button>`
        )
        .join("")}
    </nav>
    ${showFilterBar ? `<div class="filter-bar">${hostSelector}${agentPills}${presetPills}</div>` : ""}
    <main class="content">
      ${errorBanner}
      ${bodyHtml}
    </main>
    <footer class="footer">
      <span>${esc(t(locale, "lastUpdated"))}: ${fmtTime(last_refresh_at ?? projection?.generated_at)}</span>
      <span>${refreshing ? esc(t(locale, "refreshing")) : projection ? (projection.complete ? "OK" : "Partial") : "—"}</span>
    </footer>
  `;

  bindEvents();
}

function bindEvents() {
  document.getElementById("btn-refresh")?.addEventListener("click", () => {
    void triggerRefresh();
  });

  document.getElementById("btn-pin")?.addEventListener("click", async () => {
    if (!currentState) return;
    const next = !currentState.settings.pin_window;
    await invoke("set_window_pinned", { pinned: next });
    currentState.settings.pin_window = next;
    render();
  });

  document.getElementById("btn-hide")?.addEventListener("click", () => {
    void invoke("hide_window");
  });

  document.getElementById("btn-go-settings")?.addEventListener("click", () => {
    activeTab = "settings";
    render();
  });

  document.querySelectorAll<HTMLButtonElement>("[data-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      activeTab = btn.dataset.tab as TabId;
      settingsSavedNotice = false;
      render();
    });
  });

  document.getElementById("filter-host")?.addEventListener("change", (ev) => {
    const val = (ev.target as HTMLSelectElement).value;
    selectedHost = val === "" ? null : val;
    void fetchState();
  });

  document.querySelectorAll<HTMLButtonElement>("[data-agent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const val = btn.dataset.agent ?? "";
      selectedAgent = val === "" ? null : val;
      void fetchState();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-preset]").forEach((btn) => {
    btn.addEventListener("click", () => {
      selectedPreset = btn.dataset.preset as DatePreset;
      void fetchState();
    });
  });

  const form = document.getElementById("settings-form") as HTMLFormElement | null;
  form?.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    if (!currentState) return;
    const fd = new FormData(form);
    const updated: AppSettings = {
      executable: String(fd.get("executable") ?? ""),
      configuration: String(fd.get("configuration") ?? ""),
      state_directory: String(fd.get("state_directory") ?? ""),
      fleet_mode: fd.get("fleet_mode") === "true",
      auto_refresh: fd.get("auto_refresh") === "on",
      refresh_interval_seconds: Number(fd.get("refresh_interval_seconds") ?? 300),
      launch_at_login: fd.get("launch_at_login") === "on",
      language: String(fd.get("language") ?? "system") as AppSettings["language"],
      theme: String(fd.get("theme") ?? "system") as AppSettings["theme"],
      pin_window: currentState.settings.pin_window,
    };
    try {
      currentState = await invoke<AppStatePayload>("save_settings", {
        newSettings: updated,
        filter: buildFilter(),
      });
      applyTheme(currentState.settings.theme);
      settingsSavedNotice = true;
      render();
    } catch (err) {
      currentState = { ...currentState, last_error: String(err) };
      render();
    }
  });

  document.getElementById("btn-discover")?.addEventListener("click", async () => {
    try {
      const result = await invoke<unknown>("run_discover");
      discoverOutput = JSON.stringify(result, null, 2);
    } catch (err) {
      discoverOutput = `Error: ${String(err)}`;
    }
    render();
  });

  document.getElementById("btn-quit")?.addEventListener("click", () => {
    void invoke("quit_app");
  });
}

async function init() {
  window.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") {
      void invoke("hide_window");
    }
  });
  await listen("usage-state-changed", () => {
    void fetchState();
  });
  await fetchState();
}

void init();
