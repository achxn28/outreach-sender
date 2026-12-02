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
