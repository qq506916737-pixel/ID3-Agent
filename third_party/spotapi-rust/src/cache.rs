//! Opt-in bounded in-memory + optional on-disk cache for public anonymous Pathfinder reads.

use crate::errors::{Result, SpotApiError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize)]
struct CacheEnvelope {
    version: u32,
    expires: f64,
    data: Value,
}

/// Bounded LRU memory cache with optional atomic disk persistence for public Spotify reads.
pub struct ResponseCache {
    pub directory: Option<PathBuf>,
    pub ttl_secs: f64,
    pub max_entries: usize,
    pub max_bytes: usize,
    memory: Mutex<LruStore>,
}

#[derive(Default)]
struct LruStore {
    map: HashMap<String, String>,
    order: VecDeque<String>,
}

impl ResponseCache {
    pub fn new(
        directory: Option<PathBuf>,
        ttl_secs: f64,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<Self> {
        if !ttl_secs.is_finite() || ttl_secs <= 0.0 {
            return Err(SpotApiError::invalid("ttl_secs must be finite and positive"));
        }
        if max_entries == 0 || max_bytes == 0 {
            return Err(SpotApiError::invalid("Cache bounds must be positive"));
        }
        Ok(Self {
            directory,
            ttl_secs,
            max_entries,
            max_bytes,
            memory: Mutex::new(LruStore::default()),
        })
    }

    pub fn key(&self, operation: &str, variables: &Value, namespace: &str) -> String {
        let canonical = serde_json::json!([namespace, operation, variables]).to_string();
        let digest = Sha256::digest(canonical.as_bytes());
        let mut hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut encoded = {
            let mut store = self.memory.lock().unwrap();
            if let Some(val) = store.map.get(key).cloned() {
                store.order.retain(|k| k != key);
                store.order.push_back(key.to_string());
                Some(val)
            } else {
                None
            }
        };

        if encoded.is_none() {
            if let Some(dir) = &self.directory {
                let p = dir.join(format!("{key}.json"));
                if let Ok(meta) = std::fs::metadata(&p) {
                    if meta.len() as usize <= self.max_bytes + 1024 {
                        encoded = std::fs::read_to_string(&p).ok();
                    }
                }
            }
        }

        let raw = encoded?;
        if raw.len() > self.max_bytes + 1024 {
            return None;
        }
        let env: CacheEnvelope = serde_json::from_str(&raw).ok()?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        if env.version != 1
            || !env.expires.is_finite()
            || env.expires <= now
            || env.expires > now + self.ttl_secs + 1.0
        {
            return None;
        }
        env.data.is_object().then_some(env.data)
    }

    pub fn put(&self, key: &str, data: &Value) {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) || !data.is_object() {
            return;
        }
        let Ok(payload) = serde_json::to_string(data) else {
            return;
        };
        if payload.len() > self.max_bytes {
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let env = CacheEnvelope {
            version: 1,
            expires: now + self.ttl_secs,
            data: data.clone(),
        };
        let Ok(encoded) = serde_json::to_string(&env) else {
            return;
        };
        {
            let mut store = self.memory.lock().unwrap();
            store.map.insert(key.to_string(), encoded.clone());
            store.order.retain(|k| k != key);
            store.order.push_back(key.to_string());
            while store.order.len() > self.max_entries {
                if let Some(old) = store.order.pop_front() {
                    store.map.remove(&old);
                }
            }
        }
        if let Some(dir) = &self.directory {
            if std::fs::create_dir_all(dir).is_ok() {
                let tmp = dir.join(format!(".spotapi-{}.tmp", uuid::Uuid::new_v4()));
                if std::fs::write(&tmp, &encoded).is_ok() {
                    let _ = std::fs::rename(&tmp, dir.join(format!("{key}.json")));
                }
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}
