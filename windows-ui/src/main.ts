import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { esc, fmtAgentLabel, fmtTime } from "./format";
import { resolveLocale, t } from "./i18n";
import { AppSettings, AppStatePayload, DatePreset, FilterParams, SyncMode, TabId } from "./types";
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
let stateDirty = false;
let renderedView: string | undefined;

function buildFilter(): FilterParams {
  return {
    host_id: selectedHost,
    agent: selectedAgent,
    model: null,
    start_day: null,
    end_day: null,
    preset: selectedPreset,
  };
}

function applyTheme(theme: string) {
  document.documentElement.setAttribute("data-theme", theme || "system");
}

function reconcileFilters(state: AppStatePayload): boolean {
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
  return changed;
}

async function fetchState(allowReconcile = true) {
  stateDirty = false;
  try {
    const filter = buildFilter();
    const next = await invoke<AppStatePayload>("get_state", { filter });
    currentState = next;
    if (allowReconcile && reconcileFilters(next)) {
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
  const mode = settings.sync_mode || (settings.fleet_mode ? "fleet" : "local");
  const modeBadge =
    mode === "mirror"
      ? t(locale, "modeMirror")
      : mode === "fleet"
        ? t(locale, "modeFleet")
        : t(locale, "modeLocal");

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
    bodyHtml = renderSettings(settings, locale, settingsSavedNotice, discoverOutput, currentState.price_status);
  } else if (!projection || !projection.has_data) {
    bodyHtml = `<section class="card empty-state">
      <h3>${esc(t(locale, "noDataTitle"))}</h3>
      <p>${esc(t(locale, "noDataDesc"))}</p>
      <button id="btn-go-settings" class="btn primary">${esc(t(locale, "openSettings"))}</button>
    </section>`;
  } else if (activeTab === "overview") {
    bodyHtml = renderOverview(projection, locale) + `<p class="muted small">${esc(currentState.price_status)}</p>`;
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

  // A refresh replaces the scroll container. Only restore it for the same tab and filters.
  const view = JSON.stringify([activeTab, selectedHost, selectedAgent, selectedPreset]);
  const scrollTop = renderedView === view ? root.querySelector(".content")?.scrollTop : 0;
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

  renderedView = view;
  if (scrollTop) root.querySelector(".content")!.scrollTop = scrollTop;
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

  document.getElementById("btn-prices")?.addEventListener("click", async (event) => {
    const button = event.currentTarget as HTMLButtonElement;
    button.disabled = true;
    try {
      await invoke("refresh_prices");
      await fetchState();
    } finally { button.disabled = false; }
  });

  const modeSelect = document.getElementById("settings-sync-mode") as HTMLSelectElement | null;
  modeSelect?.addEventListener("change", () => {
    const isMirror = modeSelect.value === "mirror";
    const lf = document.getElementById("local-fleet-fields");
    const mf = document.getElementById("mirror-fields");
    if (lf) lf.style.display = isMirror ? "none" : "";
    if (mf) mf.style.display = isMirror ? "" : "none";
  });

  const form = document.getElementById("settings-form") as HTMLFormElement | null;
  form?.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    if (!currentState) return;
    const fd = new FormData(form);
    const syncMode = String(fd.get("sync_mode") ?? "local") as SyncMode;
    const updated: AppSettings = {
      executable: String(fd.get("executable") ?? ""),
      configuration: String(fd.get("configuration") ?? ""),
      state_directory: String(fd.get("state_directory") ?? ""),
      fleet_mode: syncMode !== "local",
      sync_mode: syncMode,
      mirror_ssh_destination: String(fd.get("mirror_ssh_destination") ?? ""),
      mirror_remote_executable: String(fd.get("mirror_remote_executable") ?? ""),
      mirror_remote_config: String(fd.get("mirror_remote_config") ?? ""),
      mirror_remote_store: String(fd.get("mirror_remote_store") ?? ""),
      auto_prices: fd.get("auto_prices") === "on",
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
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && stateDirty) {
      void fetchState();
    }
  });
  await listen("usage-state-changed", () => {
    if (document.hidden) {
      stateDirty = true;
      return;
    }
    void fetchState();
  });
  await fetchState();
}

void init();
