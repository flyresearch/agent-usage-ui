use crate::pricing::PriceCatalog;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, io::Read, path::PathBuf, time::Duration};

const CHANNEL: &str =
    include_str!("../../../offline-ui/Sources/UsageCore/Resources/price-channel.json");
const LIMIT: usize = 512 * 1024;
const CACHE_NAME: &str = "prices-v1.json";

#[derive(Deserialize)]
pub struct Channel {
    pub url: String,
    bundled_at: i64,
    deadlines: BTreeMap<String, i64>,
}

struct Edition {
    catalog: PriceCatalog,
    sequence: i64,
    issued: i64,
}

pub struct Store {
    root: PathBuf,
    pub channel: Channel,
    current: Edition,
    damaged: bool,
    pub failed: bool,
}

fn catalog_order(version: &str) -> Option<(&str, u64)> {
    let (date, rest) = version.split_once('.')?;
    if date.len() != 10
        || !date
            .bytes()
            .enumerate()
            .all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
    {
        return None;
    }
    let rev = rest.rsplit_once("-v")?.1.parse::<u64>().ok()?;
    Some((date, rev))
}

fn is_older(lhs: &str, rhs: &str) -> bool {
    match (catalog_order(lhs), catalog_order(rhs)) {
        (Some((ld, lr)), Some((rd, rr))) => (ld, lr) < (rd, rr),
        _ => false,
    }
}

pub fn check_due(elapsed: i64, failed: bool, missing: impl FnOnce() -> bool) -> bool {
    if !(0..86400).contains(&elapsed) {
        return true;
    }
    if failed {
        return elapsed >= 900;
    }
    elapsed >= 3600 && missing()
}

impl Store {
    pub fn sequence(&self) -> i64 {
        self.current.sequence
    }

    pub fn bundled() -> Self {
        let root = crate::settings::settings_file_path().with_file_name("prices");
        Self::load(
            root,
            serde_json::from_str(CHANNEL).expect("price channel"),
            chrono::Utc::now().timestamp(),
        )
    }

    fn load(root: PathBuf, channel: Channel, now: i64) -> Self {
        let bundled = PriceCatalog::bundled().expect("bundled prices");
        let mut current = Edition {
            catalog: bundled,
            sequence: 0,
            issued: channel.bundled_at,
        };
        let mut damaged = false;
        let path = root.join(CACHE_NAME);
        if path.exists() {
            let loaded = fs::metadata(&path)
                .ok()
                .filter(|m| m.len() > 0 && m.len() <= LIMIT as u64)
                .and_then(|meta| {
                    let text = fs::read_to_string(&path).ok()?;
                    let catalog = PriceCatalog::decode(&text).ok()?;
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(now)
                        .min(now);
                    Some((catalog, modified))
                });
            match loaded {
                Some((catalog, modified)) => {
                    if !is_older(&catalog.version, &current.catalog.version) {
                        current = Edition {
                            catalog,
                            sequence: 1,
                            issued: modified,
                        };
                    }
                }
                None => damaged = true,
            }
        }
        Self {
            root,
            channel,
            current,
            damaged,
            failed: false,
        }
    }

    pub fn snapshot(&self, now: i64) -> (PriceCatalog, String) {
        let mut catalog = self.current.catalog.clone();
        let count = catalog.rates.len() + catalog.references.len();
        let valid = |name: &String| self.channel.deadlines.get(name).is_none_or(|d| now < *d);
        catalog.rates.retain(|k, _| valid(k));
        catalog
            .references
            .retain(|k, v| valid(k) && catalog.rates.contains_key(v));
        let expired = count - catalog.rates.len() - catalog.references.len();
        let mut status = format!(
            "{} · {}",
            catalog.version,
            chrono::DateTime::from_timestamp(self.current.issued, 0)
                .unwrap()
                .date_naive()
        );
        if self.current.sequence == 0 {
            status.push_str(" · bundled")
        } else {
            status.push_str(" · remote")
        }
        if self.damaged {
            status.push_str(" · cache damaged")
        }
        if self.failed {
            status.push_str(" · update failed")
        }
        if now - self.current.issued >= 7 * 86400 {
            status.push_str(" · stale")
        }
        if expired > 0 {
            status.push_str(&format!(" · {expired} expired"))
        }
        if catalog.rates.is_empty() {
            status.push_str(" · unavailable")
        }
        (catalog, status)
    }

    pub fn install(&mut self, bytes: &[u8], now: i64) -> Result<(), ()> {
        if bytes.is_empty() || bytes.len() > LIMIT {
            return Err(());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ())?;
        let catalog = PriceCatalog::decode(text).map_err(|_| ())?;
        if is_older(&catalog.version, &self.current.catalog.version) {
            return Err(());
        }
        fs::create_dir_all(&self.root).map_err(|_| ())?;
        let tmp = self.root.join(".prices-v1.json.tmp");
        fs::write(&tmp, bytes).map_err(|_| ())?;
        fs::rename(&tmp, self.root.join(CACHE_NAME)).map_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
        self.damaged = false;
        self.current = Edition {
            catalog,
            sequence: 1,
            issued: now,
        };
        Ok(())
    }
}

pub fn download(url: &str) -> Result<Vec<u8>, ()> {
    if !url.starts_with("https://") {
        return Err(());
    }
    let response = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| ())?
        .get(url)
        .send()
        .map_err(|_| ())?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > LIMIT as u64)
    {
        return Err(());
    }
    let mut bytes = Vec::new();
    response
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    (bytes.len() <= LIMIT).then_some(bytes).ok_or(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_price_schedule() {
        assert!(!check_due(3599, false, || panic!("too early to scan")));
        assert!(check_due(3600, false, || true));
        assert!(!check_due(3600, false, || false));
        assert!(check_due(86400, false, || false));
        assert!(!check_due(899, true, || true));
        assert!(check_due(900, true, || false));
        assert!(check_due(-1, false, || false));
    }

    #[test]
    fn https_catalog_cache_and_downgrade_guard() {
        let root = std::env::temp_dir().join(format!(
            "agent-usage-price-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let channel = Channel {
            url: "https://example.invalid/prices-v1.json".into(),
            bundled_at: 1797638400,
            deadlines: BTreeMap::new(),
        };
        let mut store = Store::load(root.clone(), channel, 1797638400);
        assert_eq!(store.sequence(), 0);
        assert!(store.install(b"not json", 1797638400).is_err());

        let mut value: serde_json::Value =
            serde_json::from_str(include_str!(
                "../../../offline-ui/Sources/UsageCore/Resources/prices-v1.json"
            ))
            .unwrap();
        value["version"] = "2026-12-01.standard-v1".into();
        let older = serde_json::to_vec(&value).unwrap();
        assert!(store.install(&older, 1797638400).is_err());

        value["version"] = "9999-12-31.standard-v1".into();
        let newer = serde_json::to_vec(&value).unwrap();
        assert!(store.install(&newer, 1797724800).is_ok());
        assert_eq!(store.sequence(), 1);
        assert!(store.install(&older, 1797724800).is_err());

        let reloaded = Store::load(
            root.clone(),
            Channel {
                url: "https://example.invalid/prices-v1.json".into(),
                bundled_at: 1797638400,
                deadlines: BTreeMap::new(),
            },
            1797724800,
        );
        assert_eq!(reloaded.sequence(), 1);
        assert_eq!(reloaded.snapshot(1797724800).0.version, "9999-12-31.standard-v1");

        fs::write(root.join(CACHE_NAME), b"corrupt").unwrap();
        let damaged = Store::load(
            root.clone(),
            Channel {
                url: "https://example.invalid/prices-v1.json".into(),
                bundled_at: 1797638400,
                deadlines: BTreeMap::new(),
            },
            1797724800,
        );
        assert_eq!(damaged.sequence(), 0);
        assert!(damaged.damaged);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn version_ordering_handles_multidigit_revisions() {
        assert!(is_older("2026-12-19.standard-v9", "2026-12-19.standard-v12"));
        assert!(is_older("2026-12-13.standard-v99", "2026-12-19.standard-v1"));
        assert!(!is_older("2026-12-19.standard-v12", "2026-12-19.standard-v12"));
    }
}
