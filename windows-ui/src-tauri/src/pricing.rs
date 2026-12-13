use crate::model::{is_valid_label, UsageRow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const BUNDLED_PRICES_JSON: &str =
    include_str!("../../../offline-ui/Sources/UsageCore/Resources/prices-v1.json");

const RATE_SCALE: u128 = 1_000_000_000; // 10^9 fractional precision on USD per 1M tokens
const USD_DIVISOR: f64 = 1_000_000_000_000_000.0; // 10^6 tokens * 10^9 scale = 10^15

#[derive(Debug, Clone, Deserialize)]
struct RawRate {
    input: String,
    cache_read: String,
    cache_write: Option<String>,
    output: String,
    reasoning: String,
    source: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawCatalog {
    schema_version: u32,
    version: String,
    currency: String,
    basis: String,
    rates: BTreeMap<String, RawRate>,
    #[serde(default)]
    references: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct ParsedRate {
    pub input: u128,
    pub cache_read: u128,
    pub cache_write: Option<u128>,
    pub output: u128,
    pub reasoning: u128,
}

#[derive(Debug, Clone)]
pub struct PriceCatalog {
    pub version: String,
    pub rates: BTreeMap<String, ParsedRate>,
    pub references: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CostEstimate {
    pub usd: Option<f64>,
    pub priced_tokens: u64,
    pub total_tokens: u64,
    pub complete: bool,
    pub version: String,
}

fn parse_rate_decimal(text: &str) -> Result<u128, String> {
    let mut parts = text.split('.');
    let whole_str = parts.next().ok_or_else(|| "invalid_rate".to_string())?;
    let frac_str = parts.next();
    if parts.next().is_some()
        || whole_str.is_empty()
        || !whole_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid_rate".to_string());
    }
    let whole: u128 = whole_str.parse().map_err(|_| "invalid_rate".to_string())?;
    if whole > 1_000_000 {
        return Err("invalid_rate".to_string());
    }
    let frac: u128 = match frac_str {
        None => 0,
        Some(f) => {
            if f.is_empty() || f.len() > 9 || !f.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid_rate".to_string());
            }
            let padded = format!("{:0<9}", f);
            padded.parse().map_err(|_| "invalid_rate".to_string())?
        }
    };
    let scaled = whole
        .checked_mul(RATE_SCALE)
        .and_then(|v| v.checked_add(frac))
        .ok_or_else(|| "overflow".to_string())?;
    if scaled > 1_000_000 * RATE_SCALE {
        return Err("invalid_rate".to_string());
    }
    Ok(scaled)
}

impl PriceCatalog {
    pub fn bundled() -> Result<Self, String> {
        Self::decode(BUNDLED_PRICES_JSON)
    }

    pub fn decode(json_str: &str) -> Result<Self, String> {
        let raw: RawCatalog =
            serde_json::from_str(json_str).map_err(|_| "invalid_price_catalog".to_string())?;
        if raw.schema_version != 1
            || raw.currency != "USD"
            || !is_valid_label(&raw.version)
            || raw.basis != "current-list-short-context-5m-cache-peak"
            || raw.rates.is_empty()
        {
            return Err("invalid_price_catalog".to_string());
        }
        let mut rates = BTreeMap::new();
        for (model, rate) in raw.rates {
            if !is_valid_label(&model) || !rate.source.starts_with("https://") {
                return Err("invalid_price_catalog".to_string());
            }
            let parsed = ParsedRate {
                input: parse_rate_decimal(&rate.input)?,
                cache_read: parse_rate_decimal(&rate.cache_read)?,
                cache_write: match &rate.cache_write {
                    Some(v) => Some(parse_rate_decimal(v)?),
                    None => None,
                },
                output: parse_rate_decimal(&rate.output)?,
                reasoning: parse_rate_decimal(&rate.reasoning)?,
            };
            rates.insert(model, parsed);
        }
        for (model, target) in &raw.references {
            if !is_valid_label(model) || rates.contains_key(model) || !rates.contains_key(target) {
                return Err("invalid_price_catalog".to_string());
            }
        }
        Ok(Self {
            references: raw.references,
            version: raw.version,
            rates,
        })
    }

    /// Returns scaled USD in units of 10^-15 USD, or None if unpriced.
    pub fn estimate_row_scaled(&self, row: &UsageRow) -> Result<Option<u128>, String> {
        let total = row.tokens.total()?;
        let Some(rate) = self
            .rates
            .get(self.references.get(&row.model).unwrap_or(&row.model))
        else {
            return Ok(if total == 0 { Some(0) } else { None });
        };

        let mut acc: u128 = 0;
        let buckets: [(u64, Option<u128>); 5] = [
            (row.tokens.input, Some(rate.input)),
            (row.tokens.cache_read, Some(rate.cache_read)),
            (row.tokens.cache_write, rate.cache_write),
            (row.tokens.output, Some(rate.output)),
            (row.tokens.reasoning, Some(rate.reasoning)),
        ];

        for (count, maybe_price) in buckets {
            if count == 0 {
                continue;
            }
            let Some(price) = maybe_price else {
                return Ok(None);
            };
            let part = (count as u128)
                .checked_mul(price)
                .ok_or_else(|| "overflow".to_string())?;
            acc = acc
                .checked_add(part)
                .ok_or_else(|| "overflow".to_string())?;
        }
        Ok(Some(acc))
    }

    pub fn summarize(&self, rows: &[&UsageRow]) -> Result<CostEstimate, String> {
        let mut sum_scaled: u128 = 0;
        let mut priced_tokens: u64 = 0;
        let mut total_tokens: u64 = 0;
        let mut any = false;
        let mut complete = true;

        for row in rows {
            let tokens = row.tokens.total()?;
            total_tokens = total_tokens
                .checked_add(tokens)
                .ok_or_else(|| "overflow".to_string())?;
            if let Some(scaled) = self.estimate_row_scaled(row)? {
                sum_scaled = sum_scaled
                    .checked_add(scaled)
                    .ok_or_else(|| "overflow".to_string())?;
                priced_tokens = priced_tokens
                    .checked_add(tokens)
                    .ok_or_else(|| "overflow".to_string())?;
                any = true;
            } else {
                complete = false;
            }
        }

        let usd = if any || rows.is_empty() {
            Some(sum_scaled as f64 / USD_DIVISOR)
        } else {
            None
        };

        Ok(CostEstimate {
            usd,
            priced_tokens,
            total_tokens,
            complete,
            version: self.version.clone(),
        })
    }
}

pub fn scaled_to_usd(scaled: u128) -> f64 {
    scaled as f64 / USD_DIVISOR
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Tokens;

    #[test]
    fn bundled_catalog_loads_and_prices_known_model() {
        let catalog = PriceCatalog::bundled().expect("bundled catalog should parse");
        assert!(!catalog.rates.is_empty());
        let (model, rate) = catalog.rates.iter().next().unwrap();
        let row = UsageRow {
            messages: None,
            source_id: "codex".into(),
            agent: "codex".into(),
            model: model.clone(),
            day: Some("2026-11-30".into()),
            hour: Some(10),
            execution_role: Some("main".into()),
            time_basis: "event_timestamp".into(),
            tokens: Tokens {
                input: 1_000_000,
                cache_read: 0,
                cache_write: 0,
                output: 0,
                reasoning: 0,
            },
            interval: None,
            usage_kind: None,
            backend: None,
            provider: None,
        };
        let est = catalog.estimate_row_scaled(&row).unwrap().unwrap();
        assert_eq!(est, 1_000_000u128 * rate.input);
    }

    #[test]
    fn unknown_model_with_nonzero_tokens_is_unpriced() {
        let catalog = PriceCatalog::bundled().unwrap();
        let row = UsageRow {
            messages: None,
            source_id: "codex".into(),
            agent: "codex".into(),
            model: "unknown-experimental-model".into(),
            day: Some("2026-11-30".into()),
            hour: None,
            execution_role: None,
            time_basis: "event_timestamp".into(),
            tokens: Tokens {
                input: 100,
                ..Default::default()
            },
            interval: None,
            usage_kind: None,
            backend: None,
            provider: None,
        };
        assert_eq!(catalog.estimate_row_scaled(&row).unwrap(), None);
        let summary = catalog.summarize(&[&row]).unwrap();
        assert_eq!(summary.usd, None);
        assert!(!summary.complete);
        assert_eq!(summary.priced_tokens, 0);
        assert_eq!(summary.total_tokens, 100);
    }
}
