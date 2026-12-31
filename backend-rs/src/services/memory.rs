use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SEPARATOR: &str = "\n§\n";
const DEFAULT_LIMIT: usize = 2200;

#[derive(Clone)]
pub struct MemoryStore {
    path: Arc<PathBuf>,
    limit: usize,
    lock: Arc<Mutex<()>>,
}

impl MemoryStore {
    pub fn new(path: PathBuf, limit: Option<usize>) -> Self {
        Self {
            path: Arc::new(path),
            limit: limit.unwrap_or(DEFAULT_LIMIT),
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn read(&self) -> String {
        std::fs::read_to_string(self.path.as_ref())
            .map(|value| value.trim().to_string())
            .unwrap_or_default()
    }

    pub fn entries(&self) -> Vec<String> {
        self.read()
            .split(SEPARATOR)
            .map(|entry| entry.trim().to_string())
            .filter(|entry| !entry.is_empty())
            .collect()
    }

    pub fn add(&self, content: &str) -> Result<String, String> {
        let content = content.trim();
        if content.is_empty() {
            return Err("memory entry is empty".into());
        }
        let _guard = self.lock.lock().map_err(|_| "memory lock poisoned")?;
        let current = self.read();
        if self.entries().iter().any(|entry| entry == content) {
            return Err("memory entry already exists".into());
        }
        let candidate = if current.is_empty() {
            content.to_string()
        } else {
            format!("{current}{SEPARATOR}{content}")
        };
        if candidate.len() > self.limit {
            return Err(format!(
                "memory is full ({}/{}) chars; remove or shorten an entry first",
                candidate.len(),
                self.limit
            ));
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(self.path.as_ref(), candidate).map_err(|error| error.to_string())?;
        Ok(content.to_string())
    }

    pub fn remove_exact(&self, content: &str) -> Result<(), String> {
        let _guard = self.lock.lock().map_err(|_| "memory lock poisoned")?;
        let items = self.entries();
        let kept: Vec<_> = items
            .iter()
            .filter(|s| s.as_str() != content)
            .cloned()
            .collect();
        if kept.len() != items.len() {
            std::fs::write(self.path.as_ref(), kept.join(SEPARATOR)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn remove(&self, substring: &str) -> Result<usize, String> {
        let substring = substring.trim();
        if substring.is_empty() {
            return Err("substring is empty".into());
        }
        let _guard = self.lock.lock().map_err(|_| "memory lock poisoned")?;
        let entries = self.entries();
        let kept: Vec<String> = entries
            .iter()
            .filter(|entry| !entry.contains(substring))
            .cloned()
            .collect();
        let removed = entries.len() - kept.len();
        if removed > 0 {
            std::fs::write(self.path.as_ref(), kept.join(SEPARATOR))
                .map_err(|error| error.to_string())?;
        }
        Ok(removed)
    }
}
