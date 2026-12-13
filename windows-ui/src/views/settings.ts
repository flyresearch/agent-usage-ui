import { esc } from "../format";
import { Locale, t } from "../i18n";
import { AppSettings } from "../types";

export function renderSettings(
  settings: AppSettings,
  locale: Locale,
  savedNotice: boolean,
  discoverOutput: string | null,
  priceStatus: string
): string {
  const intervals = [
    { val: 60, label: "1 min" },
    { val: 300, label: "5 min" },
    { val: 900, label: "15 min" },
    { val: 1800, label: "30 min" },
    { val: 3600, label: "60 min" },
  ];

  const mode = settings.sync_mode || (settings.fleet_mode ? "fleet" : "local");
  const isMirror = mode === "mirror";

  return `
    <form id="settings-form" class="card settings-form">
      <label class="field">
        <span>${esc(t(locale, "settingsMode"))}</span>
        <select name="sync_mode" id="settings-sync-mode">
          <option value="local" ${mode === "local" ? "selected" : ""}>${esc(t(locale, "settingsLocalMode"))}</option>
          <option value="fleet" ${mode === "fleet" ? "selected" : ""}>${esc(t(locale, "settingsFleetMode"))}</option>
          <option value="mirror" ${mode === "mirror" ? "selected" : ""}>${esc(t(locale, "settingsMirrorMode"))}</option>
        </select>
      </label>
      <div id="local-fleet-fields" ${isMirror ? 'style="display:none"' : ""}>
        <label class="field">
          <span>${esc(t(locale, "settingsExecutable"))}</span>
          <input type="text" name="executable" value="${esc(settings.executable)}" spellcheck="false" />
        </label>
        <label class="field">
          <span>${esc(t(locale, "settingsConfig"))}</span>
          <input type="text" name="configuration" value="${esc(settings.configuration)}" spellcheck="false" />
        </label>
      </div>
      <div id="mirror-fields" ${isMirror ? "" : 'style="display:none"'}>
        <label class="field">
          <span>${esc(t(locale, "settingsMirrorDest"))}</span>
          <input type="text" name="mirror_ssh_destination" value="${esc(settings.mirror_ssh_destination)}" spellcheck="false" />
        </label>
        <label class="field">
          <span>${esc(t(locale, "settingsMirrorExe"))}</span>
          <input type="text" name="mirror_remote_executable" value="${esc(settings.mirror_remote_executable)}" spellcheck="false" />
        </label>
        <label class="field">
          <span>${esc(t(locale, "settingsMirrorConfig"))}</span>
          <input type="text" name="mirror_remote_config" value="${esc(settings.mirror_remote_config)}" spellcheck="false" />
        </label>
        <label class="field">
          <span>${esc(t(locale, "settingsMirrorStore"))}</span>
          <input type="text" name="mirror_remote_store" value="${esc(settings.mirror_remote_store)}" spellcheck="false" />
        </label>
      </div>
      <label class="field">
        <span>${esc(t(locale, "settingsStateDir"))}</span>
        <input type="text" name="state_directory" value="${esc(settings.state_directory)}" spellcheck="false" />
      </label>
      <div class="field">
        <span>${esc(priceStatus)}</span>
        <label class="checkbox-label">
          <input type="checkbox" name="auto_prices" ${settings.auto_prices ? "checked" : ""} />
          ${esc(t(locale, "autoPrices"))}
        </label>
        <button type="button" class="btn" id="btn-prices">${esc(t(locale, "checkPrices"))}</button>
      </div>
      <div class="field-row">
        <label class="checkbox-label">
          <input type="checkbox" name="auto_refresh" ${settings.auto_refresh ? "checked" : ""} />
          <span>${esc(t(locale, "settingsAutoRefresh"))}</span>
        </label>
        <select name="refresh_interval_seconds" class="compact-select">
          ${intervals
            .map(
              (i) =>
                `<option value="${i.val}" ${settings.refresh_interval_seconds === i.val ? "selected" : ""}>${i.label}</option>`
            )
            .join("")}
        </select>
      </div>
      <label class="checkbox-label">
        <input type="checkbox" name="launch_at_login" ${settings.launch_at_login ? "checked" : ""} />
        <span>${esc(t(locale, "settingsAutostart"))}</span>
      </label>
      <div class="field-grid-2">
        <label class="field">
          <span>${esc(t(locale, "settingsLanguage"))}</span>
          <select name="language">
            <option value="system" ${settings.language === "system" ? "selected" : ""}>${esc(t(locale, "langSystem"))}</option>
            <option value="en" ${settings.language === "en" ? "selected" : ""}>English</option>
            <option value="zh-Hans" ${settings.language === "zh-Hans" ? "selected" : ""}>简体中文</option>
            <option value="zh-Hant" ${settings.language === "zh-Hant" ? "selected" : ""}>繁體中文</option>
          </select>
        </label>
        <label class="field">
          <span>${esc(t(locale, "settingsTheme"))}</span>
          <select name="theme">
            <option value="system" ${settings.theme === "system" ? "selected" : ""}>${esc(t(locale, "themeSystem"))}</option>
            <option value="dark" ${settings.theme === "dark" ? "selected" : ""}>${esc(t(locale, "themeDark"))}</option>
            <option value="light" ${settings.theme === "light" ? "selected" : ""}>${esc(t(locale, "themeLight"))}</option>
          </select>
        </label>
      </div>
      <div class="settings-actions">
        <button type="submit" class="btn primary">${esc(t(locale, "saveSettings"))}</button>
        ${savedNotice ? `<span class="badge ok">${esc(t(locale, "saved"))}</span>` : ""}
      </div>
    </form>
    <section class="card settings-tools">
      <button type="button" id="btn-discover" class="btn">${esc(t(locale, "discoverBtn"))}</button>
      <button type="button" id="btn-quit" class="btn danger">${esc(t(locale, "quitApp"))}</button>
    </section>
    ${discoverOutput ? `<section class="card"><pre class="discover-pre">${esc(discoverOutput)}</pre></section>` : ""}
  `;
}
