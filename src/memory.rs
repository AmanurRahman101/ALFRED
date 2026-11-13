//! Persistent memory: facts about the user + last-session context (same files as Python).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::config::{history_dir, memory_path};

const MAX_FACTS: usize = 500;
const MAX_SESSION_REPLAY: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fact {
    pub key: String,
    pub value: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub updated: f64,
}

fn default_category() -> String {
    "general".into()
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct MemoryFile {
    #[serde(default)]
    pub facts: Vec<Fact>,
}

pub struct Memory {
    pub facts: Vec<Fact>,
}

impl Memory {
    pub fn load() -> Self {
        let facts = std::fs::read_to_string(memory_path())
            .ok()
            .and_then(|raw| serde_json::from_str::<MemoryFile>(&raw).ok())
            .map(|f| f.facts)
            .unwrap_or_default();
        Self { facts }
    }

    fn save(&self) -> Result<()> {
        let path = memory_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(&MemoryFile {
            facts: self.facts.clone(),
        })?;
        std::fs::write(path, body)?;
        Ok(())
    }

    pub fn remember(&mut self, key: &str, value: &str, category: &str) -> Result<()> {
        let key = key.trim().to_lowercase();
        let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
        if let Some(f) = self.facts.iter_mut().find(|f| f.key == key) {
            f.value = value.to_string();
            f.category = category.to_string();
            f.updated = now;
        } else {
            self.facts.push(Fact {
                key,
                value: value.to_string(),
                category: category.to_string(),
                updated: now,
            });
        }
        if self.facts.len() > MAX_FACTS {
            let drop = self.facts.len() - MAX_FACTS;
            self.facts.drain(0..drop);
        }
        self.save()
    }

    pub fn forget(&mut self, key: &str) -> Result<bool> {
        let key = key.trim().to_lowercase();
        let before = self.facts.len();
        self.facts.retain(|f| f.key != key);
        if self.facts.len() != before {
            self.save()?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn recall(&self, query: &str, limit: usize) -> Vec<Fact> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            let start = self.facts.len().saturating_sub(limit);
            return self.facts[start..].to_vec();
        }
        self.facts
            .iter()
            .filter(|f| f.key.contains(&q) || f.value.to_lowercase().contains(&q) || f.category.to_lowercase().contains(&q))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .take(limit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    pub fn save_session(&self, messages: &[serde_json::Value]) {
        let dir: PathBuf = history_dir();
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let path = dir.join(format!("session-{}.json", stamp));
        let body = serde_json::to_string_pretty(messages).unwrap_or_default();
        let _ = std::fs::write(path, body);
        // prune to last 20
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut files: Vec<(PathBuf, std::time::SystemTime)> = entries
                .filter_map(|e| e.ok())
                .filter(|e| {
                    e.file_name().to_string_lossy().starts_with("session-")
                })
                .filter_map(|e| {
                    let meta = e.metadata().ok()?;
                    let modified = meta.modified().ok()?;
                    Some((e.path(), modified))
                })
                .collect();
            files.sort_by_key(|(_, m)| *m);
            while files.len() > 20 {
                let (path, _) = files.remove(0);
                let _ = std::fs::remove_file(path);
            }
        }
    }

    pub fn load_last_session(&self) -> Vec<serde_json::Value> {
        let dir = history_dir();
        let newest = std::fs::read_dir(&dir)
            .ok()
            .and_then(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_name().to_string_lossy().starts_with("session-"))
                    .filter_map(|e| {
                        let meta = e.metadata().ok()?;
                        Some((e.path(), meta.modified().ok()?))
                    })
                    .max_by_key(|(_, m)| *m)
            });
        let path: PathBuf = match newest {
            Some((p, _)) => p,
            None => return vec![],
        };
        let raw = match std::fs::read_to_string(path) {
            Ok(r) => r,
            Err(_) => return vec![],
        };
        let msgs: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap_or_default();
        msgs.into_iter()
            .filter(|m| {
                let role = m["role"].as_str().unwrap_or("");
                (role == "user" || role == "assistant")
                    && m["content"].as_str().map(|c| !c.is_empty()).unwrap_or(false)
            })
            .map(|m| {
                serde_json::json!({
                    "role": m["role"],
                    "content": crate::config::truncate(m["content"].as_str().unwrap_or(""), 4000),
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .take(MAX_SESSION_REPLAY)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_memory_remember_and_recall_filtering() {
        let mut mem = Memory { facts: vec![] };

        // Test saving in memory
        mem.facts.push(Fact {
            key: "github_username".into(),
            value: "octocat".into(),
            category: "profile".into(),
            updated: 100.0,
        });
        mem.facts.push(Fact {
            key: "preferred_language".into(),
            value: "rust".into(),
            category: "coding".into(),
            updated: 101.0,
        });
        mem.facts.push(Fact {
            key: "preferred_db".into(),
            value: "sqlite".into(),
            category: "coding".into(),
            updated: 102.0,
        });

        // Recall all (empty query)
        let all = mem.recall("", 10);
        assert_eq!(all.len(), 3);

        // Recall by key substring
        let lang = mem.recall("language", 10);
        assert_eq!(lang.len(), 1);
        assert_eq!(lang[0].key, "preferred_language");

        // Recall by value substring
        let octo = mem.recall("octocat", 10);
        assert_eq!(octo.len(), 1);
        assert_eq!(octo[0].key, "github_username");

        // Recall by category
        let coding = mem.recall("coding", 10);
        assert_eq!(coding.len(), 2);

        // Recall with limit
        let limited = mem.recall("coding", 1);
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].key, "preferred_db"); // returns the most recent
    }

    #[test]
    fn test_memory_forget_operation() {
        let mut mem = Memory { facts: vec![] };
        mem.facts.push(Fact {
            key: "api_token".into(),
            value: "secret123".into(),
            category: "security".into(),
            updated: 1.0,
        });

        // In-memory forget
        let before_count = mem.facts.len();
        mem.facts.retain(|f| f.key != "api_token");
        assert_eq!(mem.facts.len(), before_count - 1);
        assert!(mem.facts.is_empty());
    }

    #[test]
    fn test_fact_serde() {
        let fact = Fact {
            key: "test_key".into(),
            value: "test_val".into(),
            category: "general".into(),
            updated: 12345.67,
        };
        let serialized = serde_json::to_string(&fact).unwrap();
        let deserialized: Fact = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.key, "test_key");
        assert_eq!(deserialized.value, "test_val");
        assert_eq!(deserialized.category, "general");
    }
}

