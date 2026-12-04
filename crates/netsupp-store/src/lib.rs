//! Where the program keeps what it must remember between two starts.
//!
//! The trait is the whole contract, so the SQLite implementation (the storage
//! milestone) can replace the in-memory one without touching a caller. The
//! in-memory store exists for tests and for the first run before the database
//! is opened; it loses everything when the process ends, and says so.

use std::collections::HashMap;
use std::sync::Mutex;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("the stored value for {0} is damaged")]
    Poisoned(String),
}

pub trait Store: Send + Sync {
    fn put(&self, key: &str, value: &str) -> Result<(), StoreError>;
    fn get(&self, key: &str) -> Result<Option<String>, StoreError>;
    fn remove(&self, key: &str) -> Result<Option<String>, StoreError>;
}

/// A store that lives only as long as the process. It is what the tests use
/// and what the program uses before the database is opened.
#[derive(Debug, Default)]
pub struct MemoryStore {
    values: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self, key: &str) -> Result<std::sync::MutexGuard<'_, HashMap<String, String>>, StoreError>
    {
        self.values
            .lock()
            .map_err(|_| StoreError::Poisoned(key.to_string()))
    }
}

impl Store for MemoryStore {
    fn put(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.lock(key)?.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self.lock(key)?.get(key).cloned())
    }

    fn remove(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self.lock(key)?.remove(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_round_trips() {
        let store = MemoryStore::new();
        assert_eq!(store.get("role").expect("a fresh store"), None);
        store.put("role", "teacher").expect("a fresh store");
        assert_eq!(
            store.get("role").expect("a fresh store"),
            Some("teacher".to_string())
        );
    }

    #[test]
    fn removing_returns_the_value_once() {
        let store = MemoryStore::new();
        store.put("code", "ABC123").expect("a fresh store");
        assert_eq!(
            store.remove("code").expect("a fresh store"),
            Some("ABC123".to_string())
        );
        assert_eq!(store.remove("code").expect("a fresh store"), None);
    }
}
