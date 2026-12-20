use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
}

impl Tokens {
    pub fn total(&self) -> Result<u64, String> {
        checked_sum(&[
            self.input,
            self.cache_read,
            self.cache_write,
            self.output,
            self.reasoning,
        ])
    }

    pub fn add_checked(&self, other: &Tokens) -> Result<Tokens, String> {
        let next = Tokens {
            input: checked_sum(&[self.input, other.input])?,
            cache_read: checked_sum(&[self.cache_read, other.cache_read])?,
            cache_write: checked_sum(&[self.cache_write, other.cache_write])?,
            output: checked_sum(&[self.output, other.output])?,
            reasoning: checked_sum(&[self.reasoning, other.reasoning])?,
        };
        let _ = next.total()?;
        Ok(next)
    }
}

pub fn checked_sum(values: &[u64]) -> Result<u64, String> {
    values.iter().try_fold(0u64, |acc, &v| {
        acc.checked_add(v).ok_or_else(|| "overflow".to_string())
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageCount {
    pub known: u64,
    pub complete: bool,
}

impl MessageCount {
    pub fn add_checked(&self, other: &MessageCount) -> Result<MessageCount, String> {
        Ok(MessageCount {
            known: self
                .known
                .checked_add(other.known)
                .ok_or_else(|| "overflow".to_string())?,
            complete: self.complete && other.complete,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageInterval {
    pub start: Option<String>,
    pub end: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRow {
    #[serde(default)]
    pub messages: Option<MessageCount>,
    pub source_id: String,
    pub agent: String,
    pub model: String,
    #[serde(default)]
    pub day: Option<String>,
    #[serde(default)]
    pub hour: Option<u8>,
    #[serde(default)]
    pub execution_role: Option<String>,
    pub time_basis: String,
    pub tokens: Tokens,
    #[serde(default)]
    pub interval: Option<UsageInterval>,
    #[serde(default)]
    pub usage_kind: Option<String>,
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStatus {
    pub source_id: String,
    pub status: String,
    pub files: u64,
    #[serde(default)]
    pub cache_hits: u64,
    #[serde(default)]
    pub bytes_read: u64,
    #[serde(default)]
    pub coverage: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSnapshot {
    pub schema_version: u32,
    pub host_id: String,
    pub configuration_fingerprint: String,
    pub generated_at: String,
    pub timezone: String,
    pub complete: bool,
    pub coverage_complete: bool,
    pub rows: Vec<UsageRow>,
    pub totals: Tokens,
    pub sources: Vec<SourceStatus>,
    #[serde(default)]
    pub sqlite_version: Option<String>,
    #[serde(default)]
    pub parser_version: Option<String>,
    #[serde(default)]
    pub collector_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetHost {
    pub host_id: String,
    pub state: String,
    pub included: bool,
    #[serde(default)]
    pub last_success_at: Option<String>,
    #[serde(default)]
    pub last_attempt_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub failed_source_id: Option<String>,
    #[serde(default)]
    pub snapshot: Option<UsageSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetSnapshot {
    pub schema_version: u32,
    pub kind: String,
    pub configuration_fingerprint: String,
    pub generated_at: String,
    pub complete: bool,
    pub coverage_complete: bool,
    pub totals: Option<Tokens>,
    pub hosts: Vec<FleetHost>,
}

#[derive(Debug, Clone)]
pub enum CollectionResult {
    Local(UsageSnapshot),
    Fleet(FleetSnapshot),
}

pub fn is_valid_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

// Match the r24+ collector grammar without widening host and source labels.
fn is_valid_model_id(value: &str) -> bool {
    is_valid_label(value)
        || (value.len() <= 192
            && !value.contains(":/")
            && value.split(['/', ':']).all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
            }))
}

pub fn is_valid_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_valid_instant(value: &str) -> bool {
    DateTime::<FixedOffset>::parse_from_rfc3339(value).is_ok()
}

fn parse_instant(value: &str) -> Result<DateTime<FixedOffset>, String> {
    DateTime::<FixedOffset>::parse_from_rfc3339(value).map_err(|_| "invalid_snapshot".to_string())
}

fn instant_sgt_day(dt: DateTime<FixedOffset>) -> String {
    let sgt = FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
    dt.with_timezone(&sgt).format("%Y-%m-%d").to_string()
}

fn is_valid_day(value: &str) -> bool {
    value.len() == 10 && NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

impl UsageSnapshot {
    pub fn decode_and_validate(data: &[u8]) -> Result<Self, String> {
        let snap: Self =
            serde_json::from_slice(data).map_err(|_| "invalid_snapshot".to_string())?;
        snap.validate()?;
        Ok(snap)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1
            || !self.complete
            || self.timezone != "Asia/Singapore"
            || !is_valid_label(&self.host_id)
            || !is_valid_fingerprint(&self.configuration_fingerprint)
            || !is_valid_instant(&self.generated_at)
        {
            return Err("invalid_snapshot".to_string());
        }

        let mut source_ids = HashSet::new();
        for src in &self.sources {
            if !matches!(
                src.status.as_str(),
                "ok" | "empty" | "partial" | "unmetered"
            ) || !is_valid_label(&src.source_id)
                || !source_ids.insert(src.source_id.as_str())
            {
                return Err("invalid_snapshot".to_string());
            }
        }

        let mut sum = Tokens::default();
        for row in &self.rows {
            if !source_ids.contains(row.source_id.as_str())
                || !is_valid_model_id(&row.model)
                || !matches!(
                    row.agent.as_str(),
                    "codex"
                        | "claude"
                        | "agy"
                        | "hermes"
                        | "openclaw"
                        | "workbuddy"
                        | "dsh"
                        | "pi"
                        | "opencode"
                        | "kimi"
                        | "qwen"
                        | "grok"
                        | "gemini"
                        | "copilot"
                        | "cursor"
                        | "antigravity"
                )
            {
                return Err("invalid_snapshot".to_string());
            }
            if let Some(hour) = row.hour {
                if hour > 23 || row.day.is_none() || row.time_basis != "event_timestamp" {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(role) = &row.execution_role {
                if !matches!(role.as_str(), "main" | "subagent") {
                    return Err("invalid_snapshot".to_string());
                }
            }
            match &row.day {
                None => {
                    if !matches!(
                        row.time_basis.as_str(),
                        "unallocated" | "unallocated_interval"
                    ) {
                        return Err("invalid_snapshot".to_string());
                    }
                }
                Some(day) => {
                    if !matches!(
                        row.time_basis.as_str(),
                        "event_timestamp" | "aggregate_interval"
                    ) || !is_valid_day(day)
                    {
                        return Err("invalid_snapshot".to_string());
                    }
                }
            }
            if let Some(kind) = &row.usage_kind {
                if !matches!(kind.as_str(), "main" | "auxiliary" | "residual") {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(backend) = &row.backend {
                if !is_valid_label(backend) {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(provider) = &row.provider {
                if !is_valid_label(provider) {
                    return Err("invalid_snapshot".to_string());
                }
            }
            let expects_interval = matches!(
                row.time_basis.as_str(),
                "aggregate_interval" | "unallocated_interval"
            );
            if expects_interval != row.interval.is_some() {
                return Err("invalid_snapshot".to_string());
            }
            if let Some(bounds) = &row.interval {
                let start = match &bounds.start {
                    Some(s) => Some(parse_instant(s)?),
                    None => None,
                };
                let end = match &bounds.end {
                    Some(e) => Some(parse_instant(e)?),
                    None => None,
                };
                if start.is_none() && end.is_none() {
                    return Err("invalid_snapshot".to_string());
                }
                if let (Some(s), Some(e)) = (start, end) {
                    if s > e {
                        return Err("invalid_snapshot".to_string());
                    }
                }
                if let Some(day) = &row.day {
                    let (Some(s), Some(e)) = (start, end) else {
                        return Err("invalid_snapshot".to_string());
                    };
                    if instant_sgt_day(s) != *day || instant_sgt_day(e) != *day {
                        return Err("invalid_snapshot".to_string());
                    }
                }
            }
            sum = sum.add_checked(&row.tokens)?;
        }

        if sum != self.totals {
            return Err("invalid_snapshot".to_string());
        }
        Ok(())
    }
}

impl FleetSnapshot {
    pub fn decode_and_validate(data: &[u8]) -> Result<Self, String> {
        let fleet: Self =
            serde_json::from_slice(data).map_err(|_| "invalid_snapshot".to_string())?;
        fleet.validate()?;
        Ok(fleet)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1
            || self.kind != "fleet_snapshot"
            || self.hosts.is_empty()
            || !is_valid_fingerprint(&self.configuration_fingerprint)
            || !is_valid_instant(&self.generated_at)
        {
            return Err("invalid_snapshot".to_string());
        }

        let mut host_ids = HashSet::new();
        let mut sum = Tokens::default();
        let mut any = false;
        let mut all_fresh = true;
        let mut all_coverage = true;

        for host in &self.hosts {
            if !is_valid_label(&host.host_id) || !host_ids.insert(host.host_id.as_str()) {
                return Err("invalid_snapshot".to_string());
            }
            if !matches!(
                host.state.as_str(),
                "fresh" | "stale" | "never_collected" | "configuration_changed"
            ) {
                return Err("invalid_snapshot".to_string());
            }
            let expected_included = matches!(host.state.as_str(), "fresh" | "stale");
            if host.included != expected_included {
                return Err("invalid_snapshot".to_string());
            }
            if let Some(err) = &host.error {
                if !is_valid_label(err) {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(src) = &host.failed_source_id {
                if !is_valid_label(src) || host.error.is_none() {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(ts) = &host.last_success_at {
                if !is_valid_instant(ts) {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(ts) = &host.last_attempt_at {
                if !is_valid_instant(ts) {
                    return Err("invalid_snapshot".to_string());
                }
            }
            if let Some(snap) = &host.snapshot {
                if snap.host_id != host.host_id
                    || host.state == "never_collected"
                    || host.last_success_at.is_none()
                {
                    return Err("invalid_snapshot".to_string());
                }
                snap.validate()?;
                if host.included {
                    sum = sum.add_checked(&snap.totals)?;
                    any = true;
                    all_coverage = all_coverage && snap.coverage_complete;
                }
            } else if host.state != "never_collected"
                || host.included
                || host.last_success_at.is_some()
            {
                return Err("invalid_snapshot".to_string());
            }
            if host.state == "fresh" && host.error.is_some() {
                return Err("invalid_snapshot".to_string());
            }
            all_fresh = all_fresh && host.state == "fresh";
            if !host.included {
                all_coverage = false;
            }
        }

        let expected_totals = if any { Some(sum) } else { None };
        if self.totals != expected_totals
            || self.complete != all_fresh
            || self.coverage_complete != (all_coverage && all_fresh)
        {
            return Err("invalid_snapshot".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_snapshot(row: UsageRow) -> UsageSnapshot {
        let totals = row.tokens.clone();
        UsageSnapshot {
            schema_version: 1,
            host_id: "test-host".into(),
            configuration_fingerprint: "b".repeat(64),
            generated_at: "2026-11-30T08:00:00+00:00".into(),
            timezone: "Asia/Singapore".into(),
            complete: true,
            coverage_complete: true,
            rows: vec![row],
            totals,
            sources: vec![SourceStatus {
                source_id: "hermes".into(),
                status: "ok".into(),
                files: 1,
                cache_hits: 0,
                bytes_read: 100,
                coverage: BTreeMap::new(),
            }],
            sqlite_version: None,
            parser_version: None,
            collector_version: None,
        }
    }

    #[test]
    fn accepts_dsh_usage_and_rejects_unknown_agents() {
        let row = serde_json::from_value(serde_json::json!({
            "source_id": "dsh", "agent": "dsh", "model": "example-model",
            "time_basis": "event_timestamp", "day": "2026-11-30", "hour": 9,
            "tokens": {"input": 10, "cache_read": 0, "cache_write": 0, "output": 2, "reasoning": 1}
        }))
        .unwrap();
        let mut snapshot = base_snapshot(row);
        snapshot.sources[0].source_id = "dsh".into();
        let data = serde_json::to_vec(&snapshot).unwrap();
        assert_eq!(UsageSnapshot::decode_and_validate(&data).unwrap(), snapshot);
        for agent in [
            "pi",
            "opencode",
            "kimi",
            "qwen",
            "grok",
            "gemini",
            "copilot",
            "cursor",
            "antigravity",
        ] {
            snapshot.rows[0].agent = agent.into();
            snapshot.rows[0].model = "vendor/model:free".into();
            snapshot.validate().unwrap();
        }
        for invalid in [
            "/home/private",
            "bad//model",
            "a/../b",
            "https://example.org",
            "email@example.org",
        ] {
            snapshot.rows[0].model = invalid.into();
            assert!(snapshot.validate().is_err());
        }
        snapshot.rows[0].model = "example-model".into();
        snapshot.rows[0].agent = "unexpected".into();
        assert!(snapshot.validate().is_err());
    }

    #[test]
    fn validates_interval_and_usage_kind() {
        let valid_row = UsageRow {
            messages: None,
            source_id: "hermes".into(),
            agent: "hermes".into(),
            model: "gpt-5".into(),
            day: Some("2026-11-30".into()),
            hour: None,
            execution_role: None,
            time_basis: "aggregate_interval".into(),
            tokens: Tokens {
                input: 10,
                ..Default::default()
            },
            interval: Some(UsageInterval {
                start: Some("2026-11-30T01:00:00+08:00".into()),
                end: Some("2026-11-30T02:00:00+08:00".into()),
            }),
            usage_kind: Some("auxiliary".into()),
            backend: Some("codex".into()),
            provider: Some("openai".into()),
        };
        assert!(base_snapshot(valid_row.clone()).validate().is_ok());

        let mut bad_kind = valid_row.clone();
        bad_kind.usage_kind = Some("invalid_kind".into());
        assert!(base_snapshot(bad_kind).validate().is_err());

        let mut reversed = valid_row.clone();
        reversed.interval = Some(UsageInterval {
            start: Some("2026-11-30T03:00:00+08:00".into()),
            end: Some("2026-11-30T02:00:00+08:00".into()),
        });
        assert!(base_snapshot(reversed).validate().is_err());

        let mut missing_interval = valid_row;
        missing_interval.interval = None;
        assert!(base_snapshot(missing_interval).validate().is_err());
    }
}
