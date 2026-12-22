mod collector;
mod model;
mod price_updates;
mod pricing;
mod projection;
mod settings;

use model::CollectionResult;
use pricing::PriceCatalog;
use projection::{DashboardProjection, FilterParams};
use serde::Serialize;
use settings::AppSettings;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WindowEvent};

/// Exercise the Settings updater without opening the dashboard or collecting.
pub fn refresh_price_channel() -> Result<(), String> {
    let mut store = price_updates::Store::bundled();
    let bytes = price_updates::download(&store.channel.url).map_err(|_| "download")?;
    store
        .install(&bytes, chrono::Utc::now().timestamp())
        .map_err(|_| "install")?;
    let (catalog, _) = store.snapshot(chrono::Utc::now().timestamp());
    let result = serde_json::json!({"version":catalog.version,"sequence":store.sequence()});
    serde_json::to_writer(std::io::stdout(), &result).map_err(|e| e.to_string())
}

/// Verify the installed price catalog using a row on stdin, without starting the GUI.
pub fn check_price(active: bool) -> Result<(), String> {
    let row: model::UsageRow =
        serde_json::from_reader(std::io::stdin()).map_err(|e| e.to_string())?;
    let catalog = if active {
        price_updates::Store::bundled()
            .snapshot(chrono::Utc::now().timestamp())
            .0
    } else {
        PriceCatalog::bundled()?
    };
    let usd = catalog
        .estimate_row_scaled(&row)?
        .map(pricing::scaled_to_usd);
    let result = serde_json::json!({
        "version": catalog.version,
        "reference": catalog.references.get(&row.model),
        "usd": usd
    });
    serde_json::to_writer(std::io::stdout(), &result).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct AppStatePayload {
    pub settings: AppSettings,
    pub price_status: String,
    pub refreshing: bool,
    pub last_error: Option<String>,
    pub last_refresh_at: Option<String>,
    pub projection: Option<DashboardProjection>,
}

struct SharedState {
    settings: Mutex<AppSettings>,
    latest: Mutex<Option<Arc<CollectionResult>>>,
    last_error: Mutex<Option<String>>,
    last_refresh_at: Mutex<Option<String>>,
    last_attempt: Mutex<Option<Instant>>,
    refreshing: AtomicBool,
    prices: Mutex<price_updates::Store>,
    downloading: AtomicBool,
}

impl SharedState {
    fn new() -> Self {
        let settings = AppSettings::load();

        let (latest, last_error) = match collector::restore(&settings) {
            Ok(res) => (Some(Arc::new(res)), None),
            Err(err) if err == "no_saved_snapshot" => (None, None),
            Err(err) => (None, Some(err)),
        };
        Self {
            settings: Mutex::new(settings),
            latest: Mutex::new(latest),
            last_error: Mutex::new(last_error),
            last_refresh_at: Mutex::new(None),
            last_attempt: Mutex::new(None),
            refreshing: AtomicBool::new(false),
            prices: Mutex::new(price_updates::Store::bundled()),
            downloading: AtomicBool::new(false),
        }
    }

    fn build_payload(&self, filter: &FilterParams) -> AppStatePayload {
        let settings = self.settings.lock().unwrap().clone();
        let refreshing = self.refreshing.load(Ordering::SeqCst);
        let last_error = self.last_error.lock().unwrap().clone();
        let last_refresh_at = self.last_refresh_at.lock().unwrap().clone();
        let latest = self.latest.lock().unwrap().clone();
        let (catalog, price_status) = self.price_snapshot();
        let (projection, proj_err) = match latest.as_deref() {
            Some(res) => match projection::project(res, filter, &catalog) {
                Ok(p) => (Some(p), None),
                Err(e) => (None, Some(e)),
            },
            None => (None, None),
        };
        AppStatePayload {
            settings,
            price_status,
            refreshing,
            last_error: last_error.or(proj_err),
            last_refresh_at,
            projection,
        }
    }

    fn price_snapshot(&self) -> (PriceCatalog, String) {
        self.prices
            .lock()
            .unwrap()
            .snapshot(chrono::Utc::now().timestamp())
    }

    fn missing_price(&self) -> bool {
        let latest = self.latest.lock().unwrap().clone();
        let catalog = self.price_snapshot().0;
        let missing = |snapshot: &model::UsageSnapshot| {
            snapshot.rows.iter().any(|row| {
                row.model != "unknown"
                    && !catalog.rates.contains_key(&row.model)
                    && !catalog.references.contains_key(&row.model)
            })
        };
        match latest.as_deref() {
            Some(CollectionResult::Local(snapshot)) => missing(snapshot),
            Some(CollectionResult::Fleet(fleet)) => fleet
                .hosts
                .iter()
                .filter(|host| host.included)
                .filter_map(|host| host.snapshot.as_ref())
                .any(missing),
            None => false,
        }
    }

    fn check_prices(&self, manual: bool) {
        let marker = settings::settings_file_path().with_file_name("price-check-time");
        let now = chrono::Utc::now().timestamp();
        if !manual {
            if !self.settings.lock().unwrap().auto_prices {
                return;
            }
            if let Some(last) = std::fs::read_to_string(&marker)
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
            {
                let failed = self.prices.lock().unwrap().failed;
                if !price_updates::check_due(now.saturating_sub(last), failed, || {
                    self.missing_price()
                }) {
                    return;
                }
            }
        }
        if self.downloading.swap(true, Ordering::SeqCst) {
            return;
        }
        let url = self.prices.lock().unwrap().channel.url.clone();
        let result = price_updates::download(&url);
        let mut store = self.prices.lock().unwrap();
        store.failed = result
            .and_then(|data| store.install(&data, chrono::Utc::now().timestamp()))
            .is_err();
        if let Some(dir) = marker.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(marker, now.to_string());
        self.downloading.store(false, Ordering::SeqCst);
    }

    fn reprice(&self, app: &AppHandle) {
        if let Some(res) = self.latest.lock().unwrap().as_ref() {
            update_tray_tooltip(app, &build_tooltip(res, &self.price_snapshot().0));
        }
        emit_state_changed_if_visible(app);
    }

    fn run_refresh(&self, app: &AppHandle, force: bool) -> Result<(), String> {
        if self
            .refreshing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("collection_busy".to_string());
        }
        *self.last_attempt.lock().unwrap() = Some(Instant::now());
        emit_state_changed_if_visible(app);
        update_tray_tooltip(app, "Agent Usage — Refreshing...");

        let settings = self.settings.lock().unwrap().clone();
        let res = collector::refresh(&settings, force);
        match res {
            Ok(collection) => {
                let tooltip = build_tooltip(&collection, &self.price_snapshot().0);
                *self.latest.lock().unwrap() = Some(Arc::new(collection));
                *self.last_error.lock().unwrap() = None;
                *self.last_refresh_at.lock().unwrap() = Some(chrono::Utc::now().to_rfc3339());
                self.refreshing.store(false, Ordering::SeqCst);
                update_tray_tooltip(app, &tooltip);
                emit_state_changed_if_visible(app);
                Ok(())
            }
            Err(err) => {
                let effective_err = if settings.effective_mode() == "local" {
                    let mut latest_guard = self.latest.lock().unwrap();
                    let stale_for_config = match latest_guard.as_deref() {
                        Some(CollectionResult::Local(snap)) => {
                            !collector::check_local_config_matches(&settings, snap)
                        }
                        _ => false,
                    };
                    if stale_for_config {
                        *latest_guard = None;
                        "configuration_changed".to_string()
                    } else {
                        err
                    }
                } else {
                    err
                };
                *self.last_error.lock().unwrap() = Some(effective_err.clone());
                self.refreshing.store(false, Ordering::SeqCst);
                update_tray_tooltip(app, &format!("Agent Usage — Error: {effective_err}"));
                emit_state_changed_if_visible(app);
                Err(effective_err)
            }
        }
    }
}

fn emit_state_changed_if_visible(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = app.emit("usage-state-changed", ());
        }
    }
}

fn build_tooltip(result: &CollectionResult, catalog: &PriceCatalog) -> String {
    let Ok(proj) = projection::project(result, &FilterParams::default(), catalog) else {
        return "Agent Usage".to_string();
    };
    let tokens = format_compact_u64(proj.overview.total_tokens);
    let cost = proj
        .overview
        .cost
        .usd
        .map(|u| format!(" · ~${u:.2}"))
        .unwrap_or_default();
    format!("Agent Usage — {tokens} tokens{cost}")
}

fn format_compact_u64(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn update_tray_tooltip(app: &AppHandle, text: &str) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        let _ = tray.set_tooltip(Some(text));
    }
}

fn position_near_tray(window: &WebviewWindow, click_pos: Option<PhysicalPosition<f64>>) {
    let Ok(win_size) = window.outer_size() else {
        return;
    };
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(mon) = monitor else {
        return;
    };
    let work = mon.work_area();
    let work_x = work.position.x;
    let work_y = work.position.y;
    let work_w = work.size.width as i32;
    let work_h = work.size.height as i32;
    let w = win_size.width as i32;
    let h = win_size.height as i32;
    let margin = 12;

    let (x, y) = if let Some(pos) = click_pos {
        let target_x = (pos.x as i32) - (w / 2);
        let clamped_x = target_x.clamp(work_x + margin, (work_x + work_w - w - margin).max(work_x));
        let clamped_y = (work_y + work_h - h - margin).max(work_y + margin);
        (clamped_x, clamped_y)
    } else {
        let x = (work_x + work_w - w - margin).max(work_x);
        let y = (work_y + work_h - h - margin).max(work_y + margin);
        (x, y)
    };
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

fn toggle_window(app: &AppHandle, click_pos: Option<PhysicalPosition<f64>>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
    } else {
        position_near_tray(&window, click_pos);
        let _ = window.show();
        let _ = window.set_focus();
        let _ = app.emit("usage-state-changed", ());
    }
}

#[tauri::command]
fn get_state(
    filter: Option<FilterParams>,
    state: tauri::State<'_, Arc<SharedState>>,
) -> AppStatePayload {
    let f = filter.unwrap_or_default();
    state.build_payload(&f)
}

#[tauri::command]
async fn refresh_now(
    filter: Option<FilterParams>,
    app: AppHandle,
    state: tauri::State<'_, Arc<SharedState>>,
) -> Result<AppStatePayload, String> {
    let shared = state.inner().clone();
    let app_clone = app.clone();
    let f = filter.unwrap_or_default();
    let join = tauri::async_runtime::spawn_blocking(move || {
        let _ = shared.run_refresh(&app_clone, true);
        shared.build_payload(&f)
    });
    join.await.map_err(|_| "refresh_task_failed".to_string())
}

#[tauri::command]
async fn refresh_prices(
    app: AppHandle,
    state: tauri::State<'_, Arc<SharedState>>,
) -> Result<(), String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        shared.check_prices(true);
        shared.reprice(&app);
    })
    .await
    .map_err(|_| "price_refresh_failed".to_string())
}

#[tauri::command]
fn save_settings(
    mut new_settings: AppSettings,
    filter: Option<FilterParams>,
    app: AppHandle,
    state: tauri::State<'_, Arc<SharedState>>,
) -> Result<AppStatePayload, String> {
    new_settings.sanitize();
    let old = state.settings.lock().unwrap().clone();
    new_settings.save()?;
    if old.launch_at_login != new_settings.launch_at_login {
        settings::sync_launch_at_login(new_settings.launch_at_login)?;
    }
    let source_changed = old.executable != new_settings.executable
        || old.configuration != new_settings.configuration
        || old.state_directory != new_settings.state_directory
        || old.fleet_mode != new_settings.fleet_mode
        || old.sync_mode != new_settings.sync_mode
        || old.mirror_ssh_destination != new_settings.mirror_ssh_destination
        || old.mirror_remote_executable != new_settings.mirror_remote_executable
        || old.mirror_remote_config != new_settings.mirror_remote_config
        || old.mirror_remote_store != new_settings.mirror_remote_store;

    *state.settings.lock().unwrap() = new_settings.clone();

    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_always_on_top(new_settings.pin_window);
    }

    if source_changed {
        match collector::restore(&new_settings) {
            Ok(res) => {
                *state.latest.lock().unwrap() = Some(Arc::new(res));
                *state.last_error.lock().unwrap() = None;
            }
            Err(err) if err == "no_saved_snapshot" => {
                *state.latest.lock().unwrap() = None;
                *state.last_error.lock().unwrap() = None;
            }
            Err(err) => {
                *state.latest.lock().unwrap() = None;
                *state.last_error.lock().unwrap() = Some(err);
            }
        }
    }

    emit_state_changed_if_visible(&app);
    Ok(state.build_payload(&filter.unwrap_or_default()))
}

#[tauri::command]
async fn run_discover(
    state: tauri::State<'_, Arc<SharedState>>,
) -> Result<serde_json::Value, String> {
    let settings = state.settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || collector::discover(&settings))
        .await
        .map_err(|_| "discover_failed".to_string())?
}

#[tauri::command]
fn set_window_pinned(
    pinned: bool,
    app: AppHandle,
    state: tauri::State<'_, Arc<SharedState>>,
) -> Result<(), String> {
    let mut cfg = state.settings.lock().unwrap();
    cfg.pin_window = pinned;
    cfg.save()?;
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_always_on_top(pinned);
    }
    Ok(())
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[cfg(windows)]
struct SingleInstanceGuard(isize);

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        extern "system" {
            fn CloseHandle(h: isize) -> i32;
        }
        if self.0 != 0 {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn acquire_single_instance_guard() -> Option<SingleInstanceGuard> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    extern "system" {
        fn CreateMutexW(
            attrs: *const std::ffi::c_void,
            initial_owner: i32,
            name: *const u16,
        ) -> isize;
        fn GetLastError() -> u32;
        fn CloseHandle(h: isize) -> i32;
    }
    let name: Vec<u16> = OsStr::new("Local\\org.flyresearch.agentusage.windows.single_instance")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle == 0 {
        return Some(SingleInstanceGuard(0));
    }
    let err = unsafe { GetLastError() };
    if err == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        return None;
    }
    Some(SingleInstanceGuard(handle))
}

#[cfg(not(windows))]
struct SingleInstanceGuard;

#[cfg(not(windows))]
fn acquire_single_instance_guard() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

fn tray_menu_labels(lang: &str) -> (&'static str, &'static str, &'static str) {
    match lang {
        "zh-Hans" => ("显示 / 隐藏 Agent Usage", "立即刷新", "退出"),
        "zh-Hant" => ("顯示 / 隱藏 Agent Usage", "立即重新整理", "結束"),
        _ => ("Show / Hide Agent Usage", "Refresh Now", "Quit"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let Some(_instance_guard) = acquire_single_instance_guard() else {
        return;
    };
    let shared = Arc::new(SharedState::new());
    let shared_for_setup = shared.clone();

    tauri::Builder::default()
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            get_state,
            refresh_now,
            refresh_prices,
            save_settings,
            run_discover,
            set_window_pinned,
            hide_window,
            quit_app,
        ])
        .setup(move |app| {
            let (lang, initial_pin) = {
                let s = shared_for_setup.settings.lock().unwrap();
                (s.language.clone(), s.pin_window)
            };
            let (lbl_toggle, lbl_refresh, lbl_quit) = tray_menu_labels(&lang);
            let show_item = MenuItem::with_id(app, "toggle", lbl_toggle, true, None::<&str>)?;
            let refresh_item = MenuItem::with_id(app, "refresh", lbl_refresh, true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", lbl_quit, true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &refresh_item, &quit_item])?;

            let initial_tooltip = {
                let latest = shared_for_setup.latest.lock().unwrap();
                match latest.as_deref() {
                    Some(res) => build_tooltip(res, &shared_for_setup.price_snapshot().0),
                    None => "Agent Usage".to_string(),
                }
            };

            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .menu(&menu)
                .tooltip(&initial_tooltip)
                .show_menu_on_left_click(false)
                .on_menu_event({
                    let state = shared_for_setup.clone();
                    move |app, event| match event.id.as_ref() {
                        "toggle" => toggle_window(app, None),
                        "refresh" => {
                            let app_handle = app.clone();
                            let st = state.clone();
                            std::thread::spawn(move || {
                                let _ = st.run_refresh(&app_handle, true);
                            });
                        }
                        "quit" => app.exit(0),
                        _ => {}
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = event
                    {
                        toggle_window(tray.app_handle(), Some(position));
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_always_on_top(initial_pin);
                position_near_tray(&window, None);
                let st_focus = shared_for_setup.clone();
                let win_clone = window.clone();
                window.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                    WindowEvent::Focused(false) => {
                        let pinned = st_focus.settings.lock().unwrap().pin_window;
                        if !pinned {
                            let _ = win_clone.hide();
                        }
                    }
                    _ => {}
                });
            }

            let prices = shared_for_setup.clone();
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut status = prices.price_snapshot().1;
                loop {
                    prices.check_prices(false);
                    let next = prices.price_snapshot().1;
                    if next != status {
                        prices.reprice(&handle);
                        status = next;
                    }
                    std::thread::sleep(Duration::from_secs(60));
                }
            });

            // Background auto-refresh loop
            let bg_app = app.handle().clone();
            let bg_state = shared_for_setup.clone();
            std::thread::spawn(move || {
                // Initial refresh shortly after startup
                std::thread::sleep(Duration::from_millis(600));
                let should_initial = {
                    let s = bg_state.settings.lock().unwrap();
                    if !s.auto_refresh {
                        false
                    } else if s.effective_mode() == "mirror" {
                        !s.mirror_ssh_destination.is_empty()
                            && !s.mirror_remote_executable.is_empty()
                            && !s.mirror_remote_config.is_empty()
                            && !s.mirror_remote_store.is_empty()
                    } else {
                        !s.executable.is_empty() && !s.configuration.is_empty()
                    }
                };
                if should_initial {
                    let _ = bg_state.run_refresh(&bg_app, false);
                }

                loop {
                    std::thread::sleep(Duration::from_secs(10));
                    let (auto_refresh, interval_secs) = {
                        let s = bg_state.settings.lock().unwrap();
                        (s.auto_refresh, s.refresh_interval_seconds)
                    };
                    if !auto_refresh {
                        continue;
                    }
                    let due = {
                        let last = bg_state.last_attempt.lock().unwrap();
                        match *last {
                            Some(t) => t.elapsed() >= Duration::from_secs(interval_secs),
                            None => true,
                        }
                    };
                    if due {
                        let _ = bg_state.run_refresh(&bg_app, false);
                    }
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Agent Usage");
}
