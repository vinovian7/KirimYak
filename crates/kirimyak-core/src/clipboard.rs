use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

/// A shared clipboard entry synchronized between Host and Web Client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub text: String,
    pub source: String,
    pub updated_at: DateTime<Utc>,
    pub sequence: u64,
}

/// Thread-safe two-way Shared Clipboard state with real-time broadcast updates.
#[derive(Clone)]
pub struct SharedClipboard {
    state: Arc<RwLock<ClipboardEntry>>,
    tx: broadcast::Sender<ClipboardEntry>,
}

impl Default for SharedClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedClipboard {
    pub fn new() -> Self {
        let initial = ClipboardEntry {
            text: String::new(),
            source: "system".to_string(),
            updated_at: Utc::now(),
            sequence: 0,
        };
        let (tx, _) = broadcast::channel(64);
        Self {
            state: Arc::new(RwLock::new(initial)),
            tx,
        }
    }

    /// Returns the latest clipboard entry.
    pub fn get(&self) -> ClipboardEntry {
        self.state
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| ClipboardEntry {
                text: String::new(),
                source: "system".to_string(),
                updated_at: Utc::now(),
                sequence: 0,
            })
    }

    /// Updates the shared clipboard and notifies all connected SSE/IPC subscribers.
    pub fn set(&self, text: String, source: impl Into<String>) -> ClipboardEntry {
        let entry = {
            let mut guard = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.sequence += 1;
            guard.text = text;
            guard.source = source.into();
            guard.updated_at = Utc::now();
            guard.clone()
        };
        let _ = self.tx.send(entry.clone());
        entry
    }

    /// Subscribes to live clipboard updates.
    pub fn subscribe(&self) -> broadcast::Receiver<ClipboardEntry> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn broadcasts_clipboard_updates() {
        let cb = SharedClipboard::new();
        let mut rx = cb.subscribe();

        let entry = cb.set("https://example.com".into(), "client");
        assert_eq!(entry.sequence, 1);

        let received = rx.recv().await.unwrap();
        assert_eq!(received.text, "https://example.com");
        assert_eq!(received.source, "client");
    }
}
