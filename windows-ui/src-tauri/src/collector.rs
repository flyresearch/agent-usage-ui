use crate::model::{
    is_valid_fingerprint, is_valid_label, CollectionResult, FleetSnapshot, UsageSnapshot,
};
use crate::settings::AppSettings;
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const OUTPUT_LIMIT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct ConfigurationIdentity {
    schema_version: u32,
    kind: String,
    host_id: String,
    configuration_fingerprint: String,
}

#[derive(Debug, Deserialize)]
struct CollectorErrorEnvelope {
    error: Option<String>,
    source_id: Option<String>,
}

pub fn refresh(settings: &AppSettings, force: bool) -> Result<CollectionResult, String> {
    match settings.effective_mode() {
        "mirror" => Ok(CollectionResult::Fleet(run_mirror_refresh(settings)?)),
        "fleet" => {
            validate_paths(settings)?;
            Ok(CollectionResult::Fleet(run_fleet(settings, true, force)?))
        }
        _ => {
            validate_paths(settings)?;
            Ok(CollectionResult::Local(run_local_refresh(settings)?))
        }
    }
}

pub fn restore(settings: &AppSettings) -> Result<CollectionResult, String> {
    match settings.effective_mode() {
        "mirror" => Ok(CollectionResult::Fleet(read_saved_mirror(settings)?)),
        "fleet" => {
            validate_paths(settings)?;
            Ok(CollectionResult::Fleet(run_fleet(settings, false, false)?))
        }
        _ => {
            validate_paths(settings)?;
            Ok(CollectionResult::Local(read_saved_local(settings)?))
        }
    }
}

pub fn discover(settings: &AppSettings) -> Result<serde_json::Value, String> {
    if settings.executable.is_empty() {
        return Err("binary_missing".to_string());
    }
    let data = execute_collector(&settings.executable, &["discover"], Duration::from_secs(15))?;
    serde_json::from_slice(&data).map_err(|_| "invalid_discover_output".to_string())
}

fn validate_paths(settings: &AppSettings) -> Result<(), String> {
    if settings.executable.is_empty() {
        return Err("binary_missing".to_string());
    }
    if settings.configuration.is_empty() {
        return Err("config_missing".to_string());
    }
    if settings.state_directory.is_empty() {
        return Err("state_dir_missing".to_string());
    }
    Ok(())
}

fn run_local_refresh(settings: &AppSettings) -> Result<UsageSnapshot, String> {
    let state_dir = PathBuf::from(&settings.state_directory);
    fs::create_dir_all(&state_dir).map_err(|_| "state_dir_create_failed".to_string())?;
    let cache_path = state_dir.join("cache.json");
    let cache_str = cache_path.to_string_lossy().into_owned();

    let data = execute_collector(
        &settings.executable,
        &[
            "collect",
            "--config",
            &settings.configuration,
            "--cache",
            &cache_str,
        ],
        Duration::from_secs(120),
    )?;
    let snapshot = UsageSnapshot::decode_and_validate(&data)?;
    check_configuration_identity(settings, &snapshot)?;
    publish_atomic(&data, &state_dir.join("snapshot.json"))?;
    Ok(snapshot)
}

fn read_saved_local(settings: &AppSettings) -> Result<UsageSnapshot, String> {
    let snap_path = Path::new(&settings.state_directory).join("snapshot.json");
    if !snap_path.is_file() {
        return Err("no_saved_snapshot".to_string());
    }
    let meta = fs::metadata(&snap_path).map_err(|_| "snapshot_read_failed".to_string())?;
    if meta.len() as usize > OUTPUT_LIMIT_BYTES {
        return Err("output_too_large".to_string());
    }
    let data = fs::read(&snap_path).map_err(|_| "snapshot_read_failed".to_string())?;
    let snapshot = UsageSnapshot::decode_and_validate(&data)?;
    check_configuration_identity(settings, &snapshot)?;
    Ok(snapshot)
}

fn run_fleet(settings: &AppSettings, sync: bool, force: bool) -> Result<FleetSnapshot, String> {
    let state_dir = PathBuf::from(&settings.state_directory);
    if sync {
        fs::create_dir_all(&state_dir).map_err(|_| "state_dir_create_failed".to_string())?;
    }
    let store_path = state_dir.join("fleet.db");
    if !sync && !store_path.is_file() {
        return Err("no_saved_snapshot".to_string());
    }
    let store_str = store_path.to_string_lossy().into_owned();
    let subcmd = if sync { "fleet-sync" } else { "fleet-report" };
    let timeout = if sync {
        Duration::from_secs(600)
    } else {
        Duration::from_secs(15)
    };
    let mut args = vec![subcmd, "--config", &settings.configuration, "--store", &store_str];
    if sync && force {
        args.push("--force");
    }
    let data = execute_collector(&settings.executable, &args, timeout)?;
    FleetSnapshot::decode_and_validate(&data)
}

fn posix_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

fn is_valid_ssh_destination(dest: &str) -> bool {
    !dest.is_empty()
        && dest.len() <= 255
        && !dest.starts_with('-')
        && dest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@:".contains(&b))
}

fn is_valid_remote_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 4096 && !path.chars().any(char::is_control)
}

fn build_mirror_remote_command(settings: &AppSettings) -> Result<String, String> {
    if !is_valid_remote_path(&settings.mirror_remote_executable)
        || !is_valid_remote_path(&settings.mirror_remote_config)
        || !is_valid_remote_path(&settings.mirror_remote_store)
    {
        return Err("invalid_mirror_config".to_string());
    }
    let args = [
        settings.mirror_remote_executable.as_str(),
        "fleet-report",
        "--config",
        settings.mirror_remote_config.as_str(),
        "--store",
        settings.mirror_remote_store.as_str(),
    ];
    Ok(args
        .into_iter()
        .map(posix_quote)
        .collect::<Vec<_>>()
        .join(" "))
}

fn run_mirror_refresh(settings: &AppSettings) -> Result<FleetSnapshot, String> {
    if settings.state_directory.is_empty() {
        return Err("state_dir_missing".to_string());
    }
    if !is_valid_ssh_destination(&settings.mirror_ssh_destination) {
        return Err("invalid_ssh_destination".to_string());
    }
    let remote_cmd = build_mirror_remote_command(settings)?;
    #[cfg(windows)]
    let ssh = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32\\OpenSSH\\ssh.exe");
    #[cfg(not(windows))]
    let ssh = PathBuf::from("/usr/bin/ssh");

    let ssh_str = ssh.to_string_lossy().into_owned();
    let args = [
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ConnectTimeout=10",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=2",
        "--",
        settings.mirror_ssh_destination.as_str(),
        remote_cmd.as_str(),
    ];
    let data = execute_process(&ssh_str, &args, Duration::from_secs(30), true)?;
    let snapshot = FleetSnapshot::decode_and_validate(&data)?;
    let state_dir = PathBuf::from(&settings.state_directory);
    fs::create_dir_all(&state_dir).map_err(|_| "state_dir_create_failed".to_string())?;
    publish_atomic(&data, &state_dir.join("mirror-snapshot.json"))?;
    Ok(snapshot)
}

fn read_saved_mirror(settings: &AppSettings) -> Result<FleetSnapshot, String> {
    if settings.state_directory.is_empty() {
        return Err("state_dir_missing".to_string());
    }
    let snap_path = Path::new(&settings.state_directory).join("mirror-snapshot.json");
    if !snap_path.is_file() {
        return Err("no_saved_snapshot".to_string());
    }
    let meta = fs::metadata(&snap_path).map_err(|_| "snapshot_read_failed".to_string())?;
    if meta.len() as usize > OUTPUT_LIMIT_BYTES {
        return Err("output_too_large".to_string());
    }
    let data = fs::read(&snap_path).map_err(|_| "snapshot_read_failed".to_string())?;
    FleetSnapshot::decode_and_validate(&data)
}

pub fn check_local_config_matches(settings: &AppSettings, snapshot: &UsageSnapshot) -> bool {
    check_configuration_identity(settings, snapshot).is_ok()
}

fn check_configuration_identity(
    settings: &AppSettings,
    snapshot: &UsageSnapshot,
) -> Result<(), String> {
    let data = execute_collector(
        &settings.executable,
        &["config-id", "--config", &settings.configuration],
        Duration::from_secs(15),
    )
    .map_err(|_| "configuration_changed".to_string())?;

    let id: ConfigurationIdentity =
        serde_json::from_slice(&data).map_err(|_| "configuration_changed".to_string())?;
    if id.schema_version != 1
        || id.kind != "configuration_identity"
        || !is_valid_label(&id.host_id)
        || !is_valid_fingerprint(&id.configuration_fingerprint)
        || id.host_id != snapshot.host_id
        || id.configuration_fingerprint != snapshot.configuration_fingerprint
    {
        return Err("configuration_changed".to_string());
    }
    Ok(())
}

pub fn write_file_atomic(dest: &Path, data: &[u8]) -> Result<(), String> {
    let pid = std::process::id();
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let stem = dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dest.with_file_name(format!("{stem}-{pid}-{nanos}.tmp"));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
        return Err("atomic_write_failed".to_string());
    }
    if replace_file_atomic(&tmp, dest).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err("atomic_rename_failed".to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn replace_file_atomic(src: &Path, dest: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }
    let src_w: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dest_w: Vec<u16> = dest
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dest_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file_atomic(src: &Path, dest: &Path) -> std::io::Result<()> {
    fs::rename(src, dest)
}

fn publish_atomic(data: &[u8], dest: &Path) -> Result<(), String> {
    write_file_atomic(dest, data).map_err(|_| "snapshot_write_failed".to_string())
}

fn execute_collector(
    executable: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    execute_process(executable, args, timeout, false)
}

fn execute_process(
    executable: &str,
    args: &[&str],
    timeout: Duration,
    clean_env: bool,
) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(executable);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    if clean_env {
        cmd.env_clear();
        for key in [
            "HOME",
            "USERPROFILE",
            "HOMEDRIVE",
            "HOMEPATH",
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "ProgramData",
            "ALLUSERSPROFILE",
            "PATH",
            "TMPDIR",
            "TEMP",
            "TMP",
            "SSH_AUTH_SOCK",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "binary_missing".to_string()
        } else {
            "collector_spawn_failed".to_string()
        }
    })?;

    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "collector_spawn_failed".to_string())?;

    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => {
                    let _ = tx.send(Ok(buf));
                    break;
                }
                Ok(n) => {
                    if buf.len().saturating_add(n) > OUTPUT_LIMIT_BYTES {
                        let _ = tx.send(Err("output_too_large".to_string()));
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                Err(_) => {
                    let _ = tx.send(Err("collection_failed".to_string()));
                    break;
                }
            }
        }
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("timed_out".to_string());
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("collection_failed".to_string());
            }
        }
    };

    let remaining = timeout
        .checked_sub(start.elapsed())
        .unwrap_or_else(|| Duration::from_millis(200));
    let data = match rx.recv_timeout(remaining.max(Duration::from_millis(500))) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(err)) => return Err(err),
        Err(_) => return Err("timed_out".to_string()),
    };

    if !status.success() {
        if let Ok(env) = serde_json::from_slice::<CollectorErrorEnvelope>(&data) {
            if let Some(code) = env.error {
                if matches!(
                    code.as_str(),
                    "configuration_changed"
                        | "fleet_configuration_changed"
                        | "invalid_fleet_config"
                        | "fleet_config_read_failed"
                ) {
                    return Err("configuration_changed".to_string());
                }
                if code == "collection_busy" {
                    return Err("collection_busy".to_string());
                }
                if let Some(src) = env.source_id {
                    if is_valid_label(&src) {
                        return Err(format!("source_failure:{src}"));
                    }
                }
                if is_valid_label(&code) {
                    return Err(code);
                }
            }
        }
        return Err("collection_failed".to_string());
    }

    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_command_quotes_paths_and_rejects_bad_destinations() {
        assert!(is_valid_ssh_destination("primary-host"));
        assert!(is_valid_ssh_destination("operator@synthetic-host.example"));
        assert!(!is_valid_ssh_destination("-oProxyCommand=bad"));
        assert!(!is_valid_ssh_destination("host;evil"));
        assert!(!is_valid_ssh_destination("host with space"));

        let mut s = AppSettings::default();
        s.mirror_remote_executable = "/opt/bin/agent-usage".into();
        s.mirror_remote_config = "/var/lib/agent-usage/fleet.json".into();
        s.mirror_remote_store = "/var/lib/agent-usage/state dir/fleet.db".into();
        let cmd = build_mirror_remote_command(&s).unwrap();
        assert_eq!(
            cmd,
            "'/opt/bin/agent-usage' 'fleet-report' '--config' '/var/lib/agent-usage/fleet.json' '--store' '/var/lib/agent-usage/state dir/fleet.db'"
        );
    }
}
