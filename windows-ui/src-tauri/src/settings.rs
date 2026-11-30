use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const ALLOWED_REFRESH_INTERVALS: [u64; 5] = [60, 300, 900, 1800, 3600];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub executable: String,
    pub configuration: String,
    pub state_directory: String,
    pub fleet_mode: bool,
    pub auto_refresh: bool,
    pub refresh_interval_seconds: u64,
    pub launch_at_login: bool,
    pub language: String,
    pub theme: String,
    pub pin_window: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let data_local = dirs::data_local_dir().unwrap_or_else(|| home.clone());

        let executable = detect_default_collector(&home);
        let fleet_cfg = home
            .join(".config")
            .join("agent-usage-fleet")
            .join("fleet.json");
        let local_cfg = detect_default_local_config(&home);

        let (fleet_mode, configuration) = if fleet_cfg.is_file() {
            (true, fleet_cfg.to_string_lossy().into_owned())
        } else {
            (false, local_cfg.to_string_lossy().into_owned())
        };

        let state_directory = data_local
            .join("AgentUsage")
            .join("state")
            .to_string_lossy()
            .into_owned();

        Self {
            executable,
            configuration,
            state_directory,
            fleet_mode,
            auto_refresh: true,
            refresh_interval_seconds: 300,
            launch_at_login: false,
            language: "system".to_string(),
            theme: "system".to_string(),
            pin_window: false,
        }
    }
}

fn detect_default_collector(home: &Path) -> String {
    let bin_name = if cfg!(windows) {
        "agent-usage.exe"
    } else {
        "agent-usage"
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                return sibling.to_string_lossy().into_owned();
            }
        }
    }

    let candidates = [
        home.join(".local").join("bin").join(bin_name),
        home.join("agent-usage").join(bin_name),
        home.join("flyresearch")
            .join("agent-usage")
            .join("target")
            .join("release")
            .join(bin_name),
    ];

    for c in candidates {
        if c.is_file() {
            return c.to_string_lossy().into_owned();
        }
    }

    bin_name.to_string()
}

fn detect_default_local_config(home: &Path) -> PathBuf {
    let dot_config = home.join(".config").join("agent-usage").join("config.json");
    if dot_config.is_file() {
        return dot_config;
    }
    if let Some(cfg_dir) = dirs::config_dir() {
        let appdata_cfg = cfg_dir.join("agent-usage").join("config.json");
        if appdata_cfg.is_file() {
            return appdata_cfg;
        }
    }
    dot_config
}

pub fn settings_file_path() -> PathBuf {
    let base = dirs::config_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("AgentUsage").join("settings.json")
}

impl AppSettings {
    pub fn load() -> Self {
        let path = settings_file_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut parsed: AppSettings = serde_json::from_str(&raw).unwrap_or_default();
        parsed.sanitize();
        parsed
    }

    pub fn sanitize(&mut self) {
        if !ALLOWED_REFRESH_INTERVALS.contains(&self.refresh_interval_seconds) {
            self.refresh_interval_seconds = 300;
        }
        if !matches!(
            self.language.as_str(),
            "system" | "en" | "zh-Hans" | "zh-Hant"
        ) {
            self.language = "system".to_string();
        }
        if !matches!(self.theme.as_str(), "system" | "dark" | "light") {
            self.theme = "system".to_string();
        }
        self.executable = self.executable.trim().to_string();
        self.configuration = self.configuration.trim().to_string();
        self.state_directory = self.state_directory.trim().to_string();
    }

    pub fn save(&self) -> Result<(), String> {
        let path = settings_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("settings_dir_error:{e}"))?;
        }
        let body =
            serde_json::to_string_pretty(self).map_err(|e| format!("settings_encode_error:{e}"))?;
        crate::collector::write_file_atomic(&path, body.as_bytes())
            .map_err(|e| format!("settings_save_error:{e}"))?;
        Ok(())
    }
}

#[cfg(windows)]
pub fn sync_launch_at_login(enabled: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x08000000;
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "AgentUsage";

    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("autostart_exe_error:{e}"))?;
        let quoted = format!("\"{}\"", exe.to_string_lossy());
        let status = Command::new("reg")
            .args([
                "add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &quoted, "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("autostart_reg_error:{e}"))?;
        if !status.success() {
            return Err("autostart_reg_failed".to_string());
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn sync_launch_at_login(_enabled: bool) -> Result<(), String> {
    Ok(())
}
