use crate::pricing::PriceCatalog;
use base64::Engine;
use ring::{digest, signature};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, io::Read, path::PathBuf, time::Duration};

const CHANNEL: &str =
    include_str!("../../../offline-ui/Sources/UsageCore/Resources/price-channel.json");
const LIMIT: usize = 512 * 1024;

#[derive(Deserialize)]
pub struct Channel {
    pub url: String,
    key: String,
    bundled_at: i64,
    deadlines: BTreeMap<String, i64>,
}
#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    version: String,
    sequence: i64,
    issued: i64,
    expires: i64,
    sha256: String,
    deadlines: BTreeMap<String, i64>,
}
struct Edition {
    meta: Manifest,
    catalog: PriceCatalog,
}
pub struct Store {
    root: PathBuf,
    pub channel: Channel,
    current: Edition,
    floor: i64,
    damaged: bool,
    pub failed: bool,
}

fn verify(bytes: &[u8], channel: &Channel, now: i64) -> Option<Edition> {
    if bytes.len() <= 64 || bytes.len() > LIMIT {
        return None;
    }
    let (sig, body) = bytes.split_at(64);
    let key = base64::engine::general_purpose::STANDARD
        .decode(&channel.key)
        .ok()?;
    signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(body, sig)
        .ok()?;
    let (header, raw) = std::str::from_utf8(body).ok()?.split_once('\n')?;
    for part in [header, raw] {
        let mut value: serde_json::Value = serde_json::from_str(part).ok()?;
        value.sort_all_objects();
        if !part.is_ascii() || serde_json::to_string(&value).ok()? != part {
            return None;
        }
    }
    let meta: Manifest = serde_json::from_str(header).ok()?;
    let catalog = PriceCatalog::decode(raw).ok()?;
    let hash: String = digest::digest(&digest::SHA256, raw.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if meta.schema != 1
        || meta.sequence <= 0
        || meta.issued <= 0
        || meta.issued > now + 300
        || meta.expires <= meta.issued
        || meta.expires - meta.issued > 45 * 86400
        || meta.version != catalog.version
        || meta.sha256 != hash
    {
        return None;
    }
    Some(Edition { meta, catalog })
}

fn cached(root: &std::path::Path) -> Vec<i64> {
    let mut ids: Vec<i64> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let id = name.to_str()?.strip_suffix(".aup")?.parse::<i64>().ok()?;
            (id > 0).then_some(id)
        })
        .collect();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids
}

impl Store {
    pub fn sequence(&self) -> i64 {
        self.current.meta.sequence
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
        let ids = cached(&root);
        let floor = ids.first().copied().unwrap_or(0);
        let bundled = || {
            let catalog = PriceCatalog::bundled().expect("bundled prices");
            Edition {
                meta: Manifest {
                    schema: 1,
                    version: catalog.version.clone(),
                    sequence: 0,
                    issued: channel.bundled_at,
                    expires: i64::MAX,
                    sha256: String::new(),
                    deadlines: channel.deadlines.clone(),
                },
                catalog,
            }
        };
        let mut damaged = false;
        let current = ids
            .into_iter()
            .find_map(|id| {
                let path = root.join(format!("{id}.aup"));
                if fs::metadata(&path).ok()?.len() > LIMIT as u64 {
                    damaged = true;
                    return None;
                }
                let Some(edition) = fs::read(path)
                    .ok()
                    .and_then(|bytes| verify(&bytes, &channel, now))
                    .filter(|edition| edition.meta.sequence == id)
                else {
                    damaged = true;
                    return None;
                };
                Some(edition)
            })
            .filter(|edition| edition.meta.issued >= channel.bundled_at)
            .unwrap_or_else(bundled);
        Self {
            root,
            channel,
            current,
            floor,
            damaged,
            failed: false,
        }
    }

    pub fn snapshot(&self, now: i64) -> (PriceCatalog, String) {
        let meta = &self.current.meta;
        let mut catalog = self.current.catalog.clone();
        let count = catalog.rates.len() + catalog.references.len();
        let valid =
            |name: &String| now < meta.expires && meta.deadlines.get(name).is_none_or(|d| now < *d);
        catalog.rates.retain(|k, _| valid(k));
        catalog
            .references
            .retain(|k, v| valid(k) && catalog.rates.contains_key(v));
        let expired = count - catalog.rates.len() - catalog.references.len();
        let mut status = format!(
            "{} · #{} · {}",
            catalog.version,
            meta.sequence,
            chrono::DateTime::from_timestamp(meta.issued, 0)
                .unwrap()
                .date_naive()
        );
        if meta.sequence == 0 {
            status.push_str(" · bundled")
        }
        if self.damaged {
            status.push_str(" · cache damaged")
        }
        if self.failed {
            status.push_str(" · update failed")
        }
        if now - meta.issued >= 7 * 86400 {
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
        let next = verify(bytes, &self.channel, now).ok_or(())?;
        let id = next.meta.sequence;
        let path = self.root.join(format!("{id}.aup"));
        if next.meta.expires <= now || id < self.floor {
            return Err(());
        }
        if id == self.floor {
            return if id == self.current.meta.sequence && fs::read(path).map_err(|_| ())? == bytes {
                Ok(())
            } else {
                Err(())
            };
        }
        fs::create_dir_all(&self.root).map_err(|_| ())?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, bytes).map_err(|_| ())?;
        fs::rename(tmp, path).map_err(|_| ())?;
        let previous = self.current.meta.sequence;
        self.floor = id;
        self.damaged = false;
        self.current = next;
        for old in cached(&self.root) {
            if old < id && old != previous {
                let _ = fs::remove_file(self.root.join(format!("{old}.aup")));
            }
        }
        Ok(())
    }
}

pub fn download(url: &str) -> Result<Vec<u8>, ()> {
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| ())?;
    let response = client.get(url).send().map_err(|_| ())?;
    if response.status() != 200 {
        return Err(());
    }
    let mut data = vec![];
    response
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| ())?;
    if data.len() > LIMIT {
        return Err(());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "run scripts/check_price_channel.py with ephemeral signed fixtures"]
    fn signed_price_channel() {
        let root = PathBuf::from(std::env::var_os("PRICE_FIXTURES").unwrap());
        let load = || {
            Store::load(
                root.join("rust"),
                serde_json::from_slice(&fs::read(root.join("channel.json")).unwrap()).unwrap(),
                1800000000,
            )
        };
        let read = |name: &str| fs::read(root.join(name)).unwrap();
        let now = 1800000000;
        let mut store = load();
        assert_eq!(store.current.meta.sequence, 0);
        for bad in ["tamper", "duplicate", "expired", "hash", "schema", "future"] {
            assert!(store.install(&read(bad), now).is_err(), "{bad}");
        }
        store.install(&read("one"), now).unwrap();
        store.install(&read("one"), now).unwrap();
        assert_eq!(load().current.meta.sequence, 1);
        assert!(store.snapshot(now).0.rates.contains_key("gpt-6.3-astra"));
        assert!(!store
            .snapshot(now + 50)
            .0
            .rates
            .contains_key("gpt-6.3-astra"));
        assert!(store.snapshot(now + 100).0.rates.is_empty());
        store.install(&read("two"), now).unwrap();
        assert!(store.install(&read("one"), now).is_err());
        assert!(store.install(&read("tamper"), now).is_err());
        assert_eq!(load().current.meta.sequence, 2);
        fs::write(root.join("rust/2.aup"), b"bad").unwrap();
        let mut recovered = load();
        assert_eq!(recovered.current.meta.sequence, 1);
        assert!(recovered.install(&read("one"), now).is_err());
        recovered.install(&read("three"), now).unwrap();
        assert_eq!(load().current.meta.sequence, 3);
    }
}
