use crate::model::{CollectionResult, MessageCount, Tokens, UsageRow};
use crate::pricing::{scaled_to_usd, CostEstimate, PriceCatalog};
use chrono::{Duration as ChronoDuration, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FilterParams {
    pub host_id: Option<String>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub start_day: Option<String>,
    pub end_day: Option<String>,
    pub preset: Option<String>,
}

fn resolve_preset_start_day(last_day: Option<&str>, preset: Option<&str>) -> Option<String> {
    let last = last_day?;
    let days: i64 = match preset? {
        "7d" => 7,
        "30d" => 30,
        "90d" => 90,
        _ => return None,
    };
    let date = NaiveDate::parse_from_str(last, "%Y-%m-%d").ok()?;
    let start = date - ChronoDuration::days(days - 1);
    Some(start.format("%Y-%m-%d").to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct HostSummary {
    pub host_id: String,
    pub state: String,
    pub included: bool,
    pub last_success_at: Option<String>,
    pub last_attempt_at: Option<String>,
    pub error: Option<String>,
    pub failed_source_id: Option<String>,
    pub total_tokens: Option<u64>,
    pub estimated_usd: Option<f64>,
    pub coverage_complete: bool,
    pub source_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct OverviewSummary {
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub messages: MessageCount,
    pub cost: CostEstimate,
    pub unallocated_tokens: u64,
    pub unallocated_hour_tokens: u64,
    pub active_days: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct DailyEntry {
    pub day: String,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub messages: MessageCount,
    pub estimated_usd: Option<f64>,
    pub by_agent: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HourlyEntry {
    pub hour: u8,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub messages: MessageCount,
    pub estimated_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelEntry {
    pub model: String,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub messages: MessageCount,
    pub estimated_usd: Option<f64>,
    pub priced: bool,
    pub reference_model: Option<String>,
    pub missing_rate: Option<&'static str>,
    pub share_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoleEntry {
    pub role: String,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub messages: MessageCount,
    pub share_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentEntry {
    pub agent: String,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub messages: MessageCount,
    pub estimated_usd: Option<f64>,
    pub share_pct: f64,
    pub roles: Vec<RoleEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceDiagnostic {
    pub host_id: String,
    pub source_id: String,
    pub status: String,
    pub files: u64,
    pub cache_hits: u64,
    pub warning_count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DashboardProjection {
    pub mode: String,
    pub generated_at: String,
    pub complete: bool,
    pub coverage_complete: bool,
    pub has_data: bool,
    pub available_hosts: Vec<String>,
    pub available_agents: Vec<String>,
    pub available_models: Vec<String>,
    pub first_day: Option<String>,
    pub last_day: Option<String>,
    pub hosts: Vec<HostSummary>,
    pub overview: OverviewSummary,
    pub daily: Vec<DailyEntry>,
    pub hourly: Vec<HourlyEntry>,
    pub models: Vec<ModelEntry>,
    pub agents: Vec<AgentEntry>,
    pub roles: Vec<RoleEntry>,
    pub sources: Vec<SourceDiagnostic>,
}

fn matches_row(row: &UsageRow, filter: &FilterParams) -> bool {
    if let Some(ref agent) = filter.agent {
        if !agent.is_empty() && &row.agent != agent {
            return false;
        }
    }
    if let Some(ref model) = filter.model {
        if !model.is_empty() && &row.model != model {
            return false;
        }
    }
    let has_start = filter.start_day.as_deref().is_some_and(|s| !s.is_empty());
    let has_end = filter.end_day.as_deref().is_some_and(|s| !s.is_empty());
    if has_start || has_end {
        let Some(ref day) = row.day else {
            return false;
        };
        if let Some(ref start) = filter.start_day {
            if !start.is_empty() && day < start {
                return false;
            }
        }
        if let Some(ref end) = filter.end_day {
            if !end.is_empty() && day > end {
                return false;
            }
        }
    }
    true
}

fn source_warning_count(coverage: &BTreeMap<String, u64>) -> u64 {
    const WARNING_KEYS: [&str; 12] = [
        "ambiguous_time_records",
        "counter_resets",
        "invalid_cache_ttl_records",
        "missing_backend_threads",
        "missing_identity_records",
        "missing_time_records",
        "negative_residual_records",
        "orphan_usage_records",
        "streaming_regressions",
        "unclassified_fork_prefix_records",
        "unclassified_usage_records",
        "unknown_model_records",
    ];
    WARNING_KEYS
        .iter()
        .filter_map(|k| coverage.get(*k))
        .copied()
        .sum()
}

pub fn project(
    result: &CollectionResult,
    filter: &FilterParams,
    catalog: &PriceCatalog,
) -> Result<DashboardProjection, String> {
    let mut available_hosts = Vec::new();
    let mut available_agents_set = BTreeSet::new();
    let mut available_models_set = BTreeSet::new();
    let mut all_days_set = BTreeSet::new();
    let mut hosts = Vec::new();
    let mut sources = Vec::new();
    let mut candidate_rows: Vec<&UsageRow> = Vec::new();

    let (mode, generated_at, complete, coverage_complete, has_data) = match result {
        CollectionResult::Local(snap) => {
            available_hosts.push(snap.host_id.clone());
            let all_refs: Vec<&UsageRow> = snap.rows.iter().collect();
            let host_cost = catalog.summarize(&all_refs)?;
            hosts.push(HostSummary {
                host_id: snap.host_id.clone(),
                state: "fresh".to_string(),
                included: true,
                last_success_at: Some(snap.generated_at.clone()),
                last_attempt_at: Some(snap.generated_at.clone()),
                error: None,
                failed_source_id: None,
                total_tokens: Some(snap.totals.total()?),
                estimated_usd: host_cost.usd,
                coverage_complete: snap.coverage_complete,
                source_count: snap.sources.len(),
            });
            for src in &snap.sources {
                sources.push(SourceDiagnostic {
                    host_id: snap.host_id.clone(),
                    source_id: src.source_id.clone(),
                    status: src.status.clone(),
                    files: src.files,
                    cache_hits: src.cache_hits,
                    warning_count: source_warning_count(&src.coverage),
                });
            }
            let host_selected = filter
                .host_id
                .as_deref()
                .map(|h| h.is_empty() || h == snap.host_id)
                .unwrap_or(true);
            for row in &snap.rows {
                available_agents_set.insert(row.agent.clone());
                available_models_set.insert(row.model.clone());
                if let Some(ref d) = row.day {
                    all_days_set.insert(d.clone());
                }
                if host_selected {
                    candidate_rows.push(row);
                }
            }
            (
                "local".to_string(),
                snap.generated_at.clone(),
                snap.complete,
                snap.coverage_complete,
                host_selected,
            )
        }
        CollectionResult::Fleet(fleet) => {
            let mut any_host_data = false;
            for host in &fleet.hosts {
                available_hosts.push(host.host_id.clone());
                let host_matches = filter
                    .host_id
                    .as_deref()
                    .map(|h| h.is_empty() || h == host.host_id)
                    .unwrap_or(true);

                let (total_tokens, estimated_usd, cov_complete, source_count) =
                    if let Some(ref snap) = host.snapshot {
                        let refs: Vec<&UsageRow> = snap.rows.iter().collect();
                        let c = catalog.summarize(&refs)?;
                        for src in &snap.sources {
                            if host_matches {
                                sources.push(SourceDiagnostic {
                                    host_id: host.host_id.clone(),
                                    source_id: src.source_id.clone(),
                                    status: src.status.clone(),
                                    files: src.files,
                                    cache_hits: src.cache_hits,
                                    warning_count: source_warning_count(&src.coverage),
                                });
                            }
                        }
                        if host.included {
                            if host_matches {
                                any_host_data = true;
                            }
                            for row in &snap.rows {
                                available_agents_set.insert(row.agent.clone());
                                available_models_set.insert(row.model.clone());
                                if let Some(ref d) = row.day {
                                    all_days_set.insert(d.clone());
                                }
                                if host_matches {
                                    candidate_rows.push(row);
                                }
                            }
                        }
                        (
                            Some(snap.totals.total()?),
                            c.usd,
                            snap.coverage_complete,
                            snap.sources.len(),
                        )
                    } else {
                        (None, None, false, 0)
                    };

                hosts.push(HostSummary {
                    host_id: host.host_id.clone(),
                    state: host.state.clone(),
                    included: host.included,
                    last_success_at: host.last_success_at.clone(),
                    last_attempt_at: host.last_attempt_at.clone(),
                    error: host.error.clone(),
                    failed_source_id: host.failed_source_id.clone(),
                    total_tokens,
                    estimated_usd,
                    coverage_complete: cov_complete,
                    source_count,
                });
            }
            (
                "fleet".to_string(),
                fleet.generated_at.clone(),
                fleet.complete,
                fleet.coverage_complete,
                any_host_data,
            )
        }
    };

    let mut effective_filter = filter.clone();
    if effective_filter
        .start_day
        .as_deref()
        .is_none_or(|s| s.is_empty())
    {
        let anchor_last_day = all_days_set.iter().next_back().map(String::as_str);
        effective_filter.start_day =
            resolve_preset_start_day(anchor_last_day, effective_filter.preset.as_deref());
    }
    let selected_rows: Vec<&UsageRow> = candidate_rows
        .into_iter()
        .filter(|row| matches_row(row, &effective_filter))
        .collect();

    let mut total_tokens_struct = Tokens::default();
    let mut total_messages = MessageCount {
        known: 0,
        complete: true,
    };
    let mut unallocated_tokens: u64 = 0;
    let mut unallocated_hour_tokens: u64 = 0;

    struct BucketAcc {
        tokens: Tokens,
        messages: MessageCount,
        cost_scaled: u128,
        any_priced: bool,
        all_priced: bool,
        by_agent: BTreeMap<String, u64>,
    }

    impl BucketAcc {
        fn new() -> Self {
            Self {
                tokens: Tokens::default(),
                messages: MessageCount {
                    known: 0,
                    complete: true,
                },
                cost_scaled: 0,
                any_priced: false,
                all_priced: true,
                by_agent: BTreeMap::new(),
            }
        }
        fn push(&mut self, row: &UsageRow, row_cost: Option<u128>) -> Result<(), String> {
            self.tokens = self.tokens.add_checked(&row.tokens)?;
            let msg = row.messages.clone().unwrap_or_default();
            self.messages = self.messages.add_checked(&msg)?;
            if let Some(c) = row_cost {
                self.cost_scaled = self
                    .cost_scaled
                    .checked_add(c)
                    .ok_or_else(|| "overflow".to_string())?;
                self.any_priced = true;
            } else {
                self.all_priced = false;
            }
            let rt = row.tokens.total()?;
            let entry = self.by_agent.entry(row.agent.clone()).or_insert(0);
            *entry = entry
                .checked_add(rt)
                .ok_or_else(|| "overflow".to_string())?;
            Ok(())
        }
        fn usd(&self) -> Option<f64> {
            if self.any_priced {
                Some(scaled_to_usd(self.cost_scaled))
            } else {
                None
            }
        }
    }

    let mut daily_map: BTreeMap<String, BucketAcc> = BTreeMap::new();
    let mut hourly_map: [BucketAcc; 24] = std::array::from_fn(|_| BucketAcc::new());
    let mut model_map: BTreeMap<String, BucketAcc> = BTreeMap::new();
    let mut agent_map: BTreeMap<String, BucketAcc> = BTreeMap::new();
    let mut agent_role_map: BTreeMap<(String, String), BucketAcc> = BTreeMap::new();
    let mut role_map: BTreeMap<String, BucketAcc> = BTreeMap::new();

    for row in &selected_rows {
        let rt = row.tokens.total()?;
        let row_cost = catalog.estimate_row_scaled(row)?;
        total_tokens_struct = total_tokens_struct.add_checked(&row.tokens)?;
        let msg = row.messages.clone().unwrap_or_default();
        total_messages = total_messages.add_checked(&msg)?;

        if let Some(ref day) = row.day {
            daily_map
                .entry(day.clone())
                .or_insert_with(BucketAcc::new)
                .push(row, row_cost)?;
        } else {
            unallocated_tokens = unallocated_tokens
                .checked_add(rt)
                .ok_or_else(|| "overflow".to_string())?;
        }

        if let Some(hour) = row.hour {
            hourly_map[hour as usize].push(row, row_cost)?;
        } else {
            unallocated_hour_tokens = unallocated_hour_tokens
                .checked_add(rt)
                .ok_or_else(|| "overflow".to_string())?;
        }

        model_map
            .entry(row.model.clone())
            .or_insert_with(BucketAcc::new)
            .push(row, row_cost)?;

        agent_map
            .entry(row.agent.clone())
            .or_insert_with(BucketAcc::new)
            .push(row, row_cost)?;

        let role = row
            .execution_role
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        agent_role_map
            .entry((row.agent.clone(), role.clone()))
            .or_insert_with(BucketAcc::new)
            .push(row, row_cost)?;
        role_map
            .entry(role)
            .or_insert_with(BucketAcc::new)
            .push(row, row_cost)?;
    }

    let grand_total = total_tokens_struct.total()?;
    let cost = catalog.summarize(&selected_rows)?;

    let mut daily = Vec::with_capacity(daily_map.len());
    for (day, acc) in daily_map {
        let tt = acc.tokens.total()?;
        let usd = acc.usd();
        daily.push(DailyEntry {
            day,
            tokens: acc.tokens,
            total_tokens: tt,
            messages: acc.messages,
            estimated_usd: usd,
            by_agent: acc.by_agent,
        });
    }

    let mut hourly = Vec::with_capacity(24);
    for (h, acc) in hourly_map.into_iter().enumerate() {
        let tt = acc.tokens.total()?;
        let usd = acc.usd();
        hourly.push(HourlyEntry {
            hour: h as u8,
            tokens: acc.tokens,
            total_tokens: tt,
            messages: acc.messages,
            estimated_usd: usd,
        });
    }

    let pct = |part: u64, whole: u64| -> f64 {
        if whole == 0 {
            0.0
        } else {
            (part as f64 / whole as f64) * 100.0
        }
    };

    let mut models: Vec<ModelEntry> = Vec::with_capacity(model_map.len());
    for (model, acc) in model_map {
        let tt = acc.tokens.total()?;
        let usd = acc.usd();
        let reference_model = catalog.references.get(&model).cloned();
        let missing_rate = if acc.all_priced {
            None
        } else if catalog
            .rates
            .contains_key(reference_model.as_ref().unwrap_or(&model))
        {
            Some("cache_write")
        } else {
            Some("model")
        };
        models.push(ModelEntry {
            reference_model,
            missing_rate,
            model,
            tokens: acc.tokens,
            total_tokens: tt,
            messages: acc.messages,
            estimated_usd: usd,
            priced: acc.all_priced,
            share_pct: pct(tt, grand_total),
        });
    }
    models.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| a.model.cmp(&b.model))
    });

    let mut agents: Vec<AgentEntry> = Vec::with_capacity(agent_map.len());
    for (agent, acc) in agent_map {
        let tt = acc.tokens.total()?;
        let usd = acc.usd();
        let mut sub_roles = Vec::new();
        for role_name in ["main", "subagent", "unknown"] {
            if let Some(r_acc) = agent_role_map.get(&(agent.clone(), role_name.to_string())) {
                let rtt = r_acc.tokens.total()?;
                sub_roles.push(RoleEntry {
                    role: role_name.to_string(),
                    tokens: r_acc.tokens.clone(),
                    total_tokens: rtt,
                    messages: r_acc.messages.clone(),
                    share_pct: pct(rtt, tt),
                });
            }
        }
        agents.push(AgentEntry {
            agent,
            tokens: acc.tokens,
            total_tokens: tt,
            messages: acc.messages,
            estimated_usd: usd,
            share_pct: pct(tt, grand_total),
            roles: sub_roles,
        });
    }
    agents.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| a.agent.cmp(&b.agent))
    });

    let mut roles = Vec::new();
    for role_name in ["main", "subagent", "unknown"] {
        if let Some(acc) = role_map.remove(role_name) {
            let tt = acc.tokens.total()?;
            roles.push(RoleEntry {
                role: role_name.to_string(),
                tokens: acc.tokens,
                total_tokens: tt,
                messages: acc.messages,
                share_pct: pct(tt, grand_total),
            });
        }
    }

    let first_day = all_days_set.iter().next().cloned();
    let last_day = all_days_set.iter().next_back().cloned();

    Ok(DashboardProjection {
        mode,
        generated_at,
        complete,
        coverage_complete,
        has_data,
        available_hosts,
        available_agents: available_agents_set.into_iter().collect(),
        available_models: available_models_set.into_iter().collect(),
        first_day,
        last_day,
        hosts,
        overview: OverviewSummary {
            tokens: total_tokens_struct,
            total_tokens: grand_total,
            messages: total_messages,
            cost,
            unallocated_tokens,
            unallocated_hour_tokens,
            active_days: daily.len(),
        },
        daily,
        hourly,
        models,
        agents,
        roles,
        sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SourceStatus, UsageSnapshot};

    fn sample_snapshot() -> UsageSnapshot {
        UsageSnapshot {
            schema_version: 1,
            host_id: "test-host".into(),
            configuration_fingerprint: "a".repeat(64),
            generated_at: "2026-11-30T08:00:00+00:00".into(),
            timezone: "Asia/Singapore".into(),
            complete: true,
            coverage_complete: false,
            rows: vec![
                UsageRow {
                    messages: Some(MessageCount {
                        known: 5,
                        complete: true,
                    }),
                    source_id: "codex".into(),
                    agent: "codex".into(),
                    model: "gpt-5".into(),
                    day: Some("2026-11-29".into()),
                    hour: Some(14),
                    execution_role: Some("main".into()),
                    time_basis: "event_timestamp".into(),
                    tokens: Tokens {
                        input: 1000,
                        cache_read: 2000,
                        cache_write: 0,
                        output: 500,
                        reasoning: 100,
                    },
                    interval: None,
                    usage_kind: None,
                    backend: None,
                    provider: None,
                },
                UsageRow {
                    messages: Some(MessageCount {
                        known: 2,
                        complete: false,
                    }),
                    source_id: "claude".into(),
                    agent: "claude".into(),
                    model: "claude-opus-4-6".into(),
                    day: Some("2026-11-30".into()),
                    hour: None,
                    execution_role: None,
                    time_basis: "event_timestamp".into(),
                    tokens: Tokens {
                        input: 500,
                        cache_read: 0,
                        cache_write: 0,
                        output: 200,
                        reasoning: 0,
                    },
                    interval: None,
                    usage_kind: None,
                    backend: None,
                    provider: None,
                },
            ],
            totals: Tokens {
                input: 1500,
                cache_read: 2000,
                cache_write: 0,
                output: 700,
                reasoning: 100,
            },
            sources: vec![
                SourceStatus {
                    source_id: "codex".into(),
                    status: "ok".into(),
                    files: 10,
                    cache_hits: 9,
                    bytes_read: 1024,
                    coverage: BTreeMap::new(),
                },
                SourceStatus {
                    source_id: "claude".into(),
                    status: "partial".into(),
                    files: 4,
                    cache_hits: 4,
                    bytes_read: 0,
                    coverage: BTreeMap::new(),
                },
            ],
            sqlite_version: None,
            parser_version: Some("p2b-13".into()),
            collector_version: Some("0.1.0".into()),
        }
    }

    #[test]
    fn projects_and_filters_before_aggregation() {
        let catalog = PriceCatalog::bundled().unwrap();
        let snap = sample_snapshot();
        snap.validate().unwrap();
        let all = project(
            &CollectionResult::Local(snap.clone()),
            &FilterParams::default(),
            &catalog,
        )
        .unwrap();
        assert_eq!(all.overview.total_tokens, 4300);
        assert_eq!(all.overview.unallocated_hour_tokens, 700);
        assert_eq!(all.hourly[14].total_tokens, 3600);
        assert_eq!(all.agents.len(), 2);

        let filtered = project(
            &CollectionResult::Local(snap),
            &FilterParams {
                agent: Some("codex".into()),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        assert_eq!(filtered.overview.total_tokens, 3600);
        assert_eq!(filtered.overview.messages.known, 5);
        assert!(filtered.overview.messages.complete);
        assert_eq!(filtered.overview.unallocated_hour_tokens, 0);
    }

    #[test]
    fn resolves_date_preset_server_side_in_single_pass() {
        assert_eq!(
            resolve_preset_start_day(Some("2026-10-12"), Some("7d")).as_deref(),
            Some("2026-10-06")
        );
        assert_eq!(
            resolve_preset_start_day(Some("2026-10-12"), Some("all")),
            None
        );
        let catalog = PriceCatalog::bundled().unwrap();
        let mut snap = sample_snapshot();
        let mut old_row = snap.rows[0].clone();
        old_row.day = Some("2026-11-01".into());
        snap.rows.push(old_row);
        let res = project(
            &CollectionResult::Local(snap),
            &FilterParams {
                preset: Some("7d".into()),
                ..Default::default()
            },
            &catalog,
        )
        .unwrap();
        assert_eq!(res.overview.total_tokens, 4300);
        assert_eq!(res.last_day.as_deref(), Some("2026-11-30"));
    }
}
