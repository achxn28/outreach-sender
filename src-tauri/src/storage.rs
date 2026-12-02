use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

type StorageResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Draft {
    id: u32,
    name: String,
    organization: String,
    campaign: String,
    to: String,
    subject: String,
    body: String,
    contact: String,
    source: String,
    state: DraftState,
    attempts: u32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
enum DraftState {
    Review,
    Approved,
    Parked,
    Skipped,
    Sending,
    Sent,
    Failed,
    #[serde(rename = "Needs check")]
    NeedsCheck,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Batch {
    drafts: Vec<Draft>,
    receipt: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct SavedBatch {
    revision: u64,
    batch: Batch,
}

pub struct Store(Connection);

impl Store {
    pub fn open(path: &Path) -> StorageResult<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS active_batch (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                revision INTEGER NOT NULL,
                payload TEXT NOT NULL
            );",
        )?;
        Ok(Self(connection))
    }

    pub fn load(&self) -> StorageResult<Option<SavedBatch>> {
        let row = self
            .0
            .query_row(
                "SELECT revision, payload FROM active_batch WHERE id = 1",
                [],
                |row| Ok((row.get::<_, u64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        row.map(|(revision, payload)| {
            Ok(SavedBatch {
                revision,
                batch: serde_json::from_str(&payload)?,
            })
        })
        .transpose()
    }

    pub fn save(&self, revision: u64, batch: &Batch) -> StorageResult<u64> {
        let payload = serde_json::to_string(batch)?;
        let changed = if revision == 0 {
            self.0.execute(
                "INSERT INTO active_batch (id, revision, payload) VALUES (1, 1, ?1)
                 ON CONFLICT(id) DO NOTHING",
                [payload],
            )?
        } else {
            self.0.execute(
                "UPDATE active_batch SET revision = revision + 1, payload = ?1
                 WHERE id = 1 AND revision = ?2",
                params![payload, revision],
            )?
        };

        if changed == 0 {
            return Err("This batch changed in another window. Reopen the app to load it.".into());
        }
        Ok(revision + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(state: DraftState) -> Batch {
        Batch {
            receipt: matches!(state, DraftState::Sent),
            drafts: vec![Draft {
                id: 1,
                name: "Sample recipient".into(),
                organization: "Sample organization".into(),
                campaign: "Professor".into(),
                to: "sample@example.org".into(),
                subject: "Edited subject".into(),
                body: "Edited body".into(),
                contact: "https://example.org/".into(),
                source: "https://example.org/".into(),
                state,
                attempts: 1,
            }],
        }
    }

    #[test]
    fn restores_edits_and_receipt_after_reopening() -> StorageResult<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("outreach.sqlite3");
        let store = Store::open(&path)?;
        assert_eq!(store.load()?, None);

        let reviewed = batch(DraftState::Approved);
        assert_eq!(store.save(0, &reviewed)?, 1);
        drop(store);
        let store = Store::open(&path)?;
        assert_eq!(store.load()?.unwrap().batch, reviewed);

        let sent = batch(DraftState::Sent);
        assert_eq!(store.save(1, &sent)?, 2);
        drop(store);
        assert_eq!(Store::open(&path)?.load()?.unwrap().batch, sent);
        Ok(())
    }

    #[test]
    fn rejects_stale_writes() -> StorageResult<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("outreach.sqlite3");
        let active = Store::open(&path)?;
        let stale = Store::open(&path)?;
        let parked = batch(DraftState::Parked);
        active.save(0, &parked)?;
        assert!(stale.save(0, &batch(DraftState::Skipped)).is_err());
        active.save(1, &parked)?;
        assert!(stale.save(1, &batch(DraftState::Skipped)).is_err());
        assert_eq!(active.load()?.unwrap().batch, parked);
        Ok(())
    }
}
