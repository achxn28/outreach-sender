#[path = "live.rs"]
pub(crate) mod live;
#[path = "schedule.rs"]
pub(crate) mod schedule;

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

pub(crate) type StorageResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Draft {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) organization: String,
    pub(crate) campaign: String,
    pub(crate) to: String,
    pub(crate) subject: String,
    pub(crate) body: String,
    pub(crate) contact: String,
    pub(crate) source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) research_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) credential_note: Option<String>,
    pub(crate) state: DraftState,
    pub(crate) attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) lead_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) simulated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) live_result: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) enum DraftState {
    Review,
    Approved,
    Parked,
    Skipped,
    Sending,
    Scheduled,
    Sent,
    Failed,
    #[serde(rename = "Needs check")]
    NeedsCheck,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Batch {
    pub(crate) drafts: Vec<Draft>,
    pub(crate) receipt: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) campaign_id: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct SavedBatch {
    pub(crate) revision: i64,
    pub(crate) batch: Batch,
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
            );
            CREATE TABLE IF NOT EXISTS archived_batches (
                batch_id TEXT PRIMARY KEY,
                payload TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS live_attempts (
                id INTEGER PRIMARY KEY,
                batch_id TEXT NOT NULL,
                campaign_id TEXT NOT NULL,
                lead_id TEXT NOT NULL,
                sender TEXT NOT NULL,
                recipient TEXT NOT NULL,
                outcome TEXT NOT NULL,
                gmail_id TEXT UNIQUE,
                accepted_at TEXT
            );
            CREATE TABLE IF NOT EXISTS sent_details (
                attempt_id INTEGER PRIMARY KEY,
                subject TEXT NOT NULL,
                body TEXT NOT NULL,
                message_id TEXT NOT NULL,
                thread_id TEXT
            );
            CREATE TABLE IF NOT EXISTS scheduled_outreach (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                batch_id TEXT NOT NULL,
                campaign_id TEXT NOT NULL,
                lead_id TEXT NOT NULL,
                sender TEXT NOT NULL,
                recipient TEXT NOT NULL,
                due_at INTEGER NOT NULL,
                draft TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'queued',
                error TEXT
            );
            CREATE INDEX IF NOT EXISTS scheduled_outreach_due
                ON scheduled_outreach (state, due_at, id);
            CREATE TABLE IF NOT EXISTS followup_attempts (
                id INTEGER PRIMARY KEY,
                initial_id INTEGER NOT NULL,
                body TEXT NOT NULL,
                outcome TEXT NOT NULL,
                gmail_id TEXT UNIQUE,
                accepted_at TEXT
            );",
        )?;
        Ok(Self(connection))
    }

    pub fn load(&self) -> StorageResult<Option<SavedBatch>> {
        Self::load_batch(&self.0)
    }

    fn load_batch(connection: &Connection) -> StorageResult<Option<SavedBatch>> {
        let row = connection
            .query_row(
                "SELECT revision, payload FROM active_batch WHERE id = 1",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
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

    pub fn save(&self, revision: i64, batch: &Batch) -> StorageResult<i64> {
        if !batch
            .drafts
            .iter()
            .any(|draft| draft.state == DraftState::Sending)
        {
            return Self::write_batch(&self.0, revision, batch);
        }
        // A batch switch and its duplicate check must see the same database state.
        let tx = self.0.unchecked_transaction()?;
        Self::validate_pending_recipients(&tx, batch)?;
        let revision = Self::write_batch(&tx, revision, batch)?;
        tx.commit()?;
        Ok(revision)
    }

    fn validate_pending_recipients(connection: &Connection, batch: &Batch) -> StorageResult<()> {
        let archived = Self::archived(connection)?;
        for pending in batch
            .drafts
            .iter()
            .filter(|draft| draft.state == DraftState::Sending)
        {
            let matches = |other: &Draft| pending.to.trim().eq_ignore_ascii_case(other.to.trim());
            let duplicate_here = batch.drafts.iter().any(|other| {
                other.id != pending.id
                    && matches!(
                        other.state,
                        DraftState::Sending | DraftState::Sent | DraftState::NeedsCheck
                    )
                    && matches(other)
            });
            let duplicate_archived = batch.campaign_id.is_some()
                && archived
                    .iter()
                    .filter(|old| old.campaign_id == batch.campaign_id)
                    .flat_map(|old| &old.drafts)
                    .any(matches);
            if duplicate_here || duplicate_archived {
                return Err(format!(
                    "Duplicate recipient on draft {}. Review the address before sending.",
                    pending.id
                )
                .into());
            }
        }
        Ok(())
    }

    fn write_batch(connection: &Connection, revision: i64, batch: &Batch) -> StorageResult<i64> {
        let payload = serde_json::to_string(batch)?;
        let changed = if revision == 0 {
            connection.execute(
                "INSERT INTO active_batch (id, revision, payload) VALUES (1, 1, ?1)
                 ON CONFLICT(id) DO NOTHING",
                [payload],
            )?
        } else {
            connection.execute(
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

    fn archived(connection: &Connection) -> StorageResult<Vec<Batch>> {
        let mut statement =
            connection.prepare("SELECT payload FROM archived_batches ORDER BY batch_id")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub(crate) fn batches(&mut self) -> StorageResult<(Option<SavedBatch>, Vec<Batch>)> {
        let tx = self.0.transaction()?;
        Ok((Self::load_batch(&tx)?, Self::archived(&tx)?))
    }

    pub(crate) fn import(&mut self, incoming: &Batch) -> StorageResult<bool> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let active = Self::load_batch(&tx)?;
        let archived = Self::archived(&tx)?;
        let existing = active
            .iter()
            .map(|saved| &saved.batch)
            .chain(archived.iter());
        if existing
            .clone()
            .any(|batch| batch.batch_id == incoming.batch_id)
        {
            return Ok(false);
        }
        for batch in existing.filter(|batch| batch.campaign_id == incoming.campaign_id) {
            for draft in &incoming.drafts {
                if batch.drafts.iter().any(|old| {
                    old.lead_id == draft.lead_id || old.to.eq_ignore_ascii_case(&draft.to)
                }) {
                    return Err(format!(
                        "Lead {} is already in batch {} for this campaign.",
                        draft.lead_id.as_deref().unwrap_or_default(),
                        batch.batch_id.as_deref().unwrap_or_default()
                    )
                    .into());
                }
            }
        }
        Self::activate(&tx, active, incoming)?;
        tx.commit()?;
        Ok(true)
    }

    pub(crate) fn reopen(&mut self, batch_id: &str) -> StorageResult<bool> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let active = Self::load_batch(&tx)?;
        if active
            .as_ref()
            .and_then(|saved| saved.batch.batch_id.as_deref())
            == Some(batch_id)
        {
            return Ok(false);
        }
        let payload: String = tx
            .query_row(
                "SELECT payload FROM archived_batches WHERE batch_id = ?1",
                [batch_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or("No archived batch with that ID.")?;
        let batch: Batch = serde_json::from_str(&payload)?;
        Self::activate(&tx, active, &batch)?;
        tx.execute(
            "DELETE FROM archived_batches WHERE batch_id = ?1",
            [batch_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    fn activate(
        connection: &Connection,
        active: Option<SavedBatch>,
        incoming: &Batch,
    ) -> StorageResult<()> {
        if let Some(active) = active.as_ref() {
            if active
                .batch
                .drafts
                .iter()
                .any(|draft| draft.state == DraftState::Sending)
            {
                return Err("Open the app to finish or recover the current simulation before switching batches.".into());
            }
            if let Some(batch_id) = active.batch.batch_id.as_ref() {
                connection.execute(
                    "INSERT INTO archived_batches (batch_id, payload) VALUES (?1, ?2)",
                    params![batch_id, serde_json::to_string(&active.batch)?],
                )?;
            }
        }
        Self::write_batch(
            connection,
            active.map_or(0, |saved| saved.revision),
            incoming,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(state: DraftState) -> Batch {
        Batch {
            receipt: matches!(state, DraftState::Sent),
            batch_id: None,
            campaign_id: None,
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
                research_note: None,
                credential_note: None,
                lead_id: None,
                simulated_at: None,
                live_result: None,
            }],
        }
    }

    fn approved_outreach(batch_id: &str, lead_id: &str, address: &str) -> Batch {
        let mut batch = batch(DraftState::Approved);
        batch.batch_id = Some(batch_id.into());
        batch.campaign_id = Some("summer".into());
        batch.drafts[0].lead_id = Some(lead_id.into());
        batch.drafts[0].to = address.into();
        batch
    }

    #[test]
    fn scheduled_delivery_survives_restart_and_batch_switch() -> StorageResult<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("outreach.sqlite3");
        let mut store = Store::open(&path)?;
        store.import(&approved_outreach("one", "lead-1", "one@example.org"))?;
        let revision = store.load()?.unwrap().revision;
        assert_eq!(
            store.schedule_approved(revision, "sender@example.org", 100, |_| Ok(()))?,
            1
        );
        assert!(store.next_due(99)?.is_none());
        assert!(store.sent_history()?.is_empty());
        store.import(&approved_outreach("two", "lead-2", "two@example.org"))?;
        drop(store);

        let mut store = Store::open(&path)?;
        let due = store.next_due(100)?.unwrap();
        store.deliver_scheduled(&due, 100, || {
            live::Outcome::Accepted("gmail-1".into(), Some("thread-1".into()))
        })?;
        store.deliver_scheduled(&due, 100, || panic!("must never send twice"))?;
        assert_eq!(store.sent_history()?.len(), 1);
        assert_eq!(store.sent_history()?[0].gmail_id, "gmail-1");
        assert_eq!(
            store.load()?.unwrap().batch.batch_id.as_deref(),
            Some("two")
        );
        assert_eq!(store.batches()?.1[0].drafts[0].state, DraftState::Sent);
        assert!(store.scheduled_entries()?.is_empty());
        Ok(())
    }

    #[test]
    fn canceled_and_uncertain_schedules_cannot_deliver_again() -> StorageResult<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        store.import(&approved_outreach("one", "lead-1", "one@example.org"))?;
        let revision = store.load()?.unwrap().revision;
        store.schedule_approved(revision, "sender@example.org", 100, |_| Ok(()))?;
        let canceled = store.next_due(100)?.unwrap();
        store.cancel_scheduled(canceled.id)?;
        let mut saved = store.load()?.unwrap();
        assert_eq!(saved.batch.drafts[0].state, DraftState::Review);
        saved.batch.drafts[0].state = DraftState::Approved;
        let revision = store.save(saved.revision, &saved.batch)?;
        store.schedule_approved(revision, "sender@example.org", 100, |_| Ok(()))?;
        let due = store.next_due(100)?.unwrap();
        assert_ne!(canceled.id, due.id);
        store.deliver_scheduled(&canceled, 100, || {
            panic!("a canceled worker snapshot must not claim a replacement")
        })?;
        store.deliver_scheduled(&due, 100, || live::Outcome::Uncertain)?;
        assert!(store.next_due(100)?.is_none());
        assert_eq!(store.scheduled_entries()?[0].state, "needs_check");
        assert_eq!(
            store.load()?.unwrap().batch.drafts[0].state,
            DraftState::NeedsCheck
        );
        assert!(store.sent_history()?.is_empty());
        assert_eq!(store.blocked_recipients()?.len(), 1);
        Ok(())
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

    #[test]
    fn imports_are_idempotent_and_archive_reviewed_edits() -> StorageResult<()> {
        let directory = tempfile::tempdir()?;
        let mut store = Store::open(&directory.path().join("outreach.sqlite3"))?;
        let mut first = batch(DraftState::Review);
        first.batch_id = Some("first".into());
        first.campaign_id = Some("professor".into());
        first.drafts[0].lead_id = Some("lead-a".into());
        assert!(store.import(&first)?);

        let mut reviewed = first.clone();
        reviewed.drafts[0].subject = "Keep this edit".into();
        reviewed.drafts[0].state = DraftState::Approved;
        store.save(1, &reviewed)?;
        assert!(!store.import(&first)?);
        assert_eq!(store.load()?.unwrap().batch, reviewed);

        let mut second = first.clone();
        second.batch_id = Some("second".into());
        assert!(store.import(&second).is_err());
        second.drafts[0].lead_id = Some("lead-b".into());
        second.drafts[0].to = "lead-b@example.org".into();
        assert!(store.import(&second)?);
        assert!(!store.import(&first)?);
        assert_eq!(store.batches()?.1, vec![reviewed.clone()]);
        assert!(store.reopen("first")?);
        assert_eq!(store.load()?.unwrap().batch, reviewed);
        Ok(())
    }

    #[test]
    fn exports_only_simulated_outcomes() -> StorageResult<()> {
        let mut saved = batch(DraftState::Sent);
        saved.batch_id = Some("first".into());
        saved.campaign_id = Some("professor".into());
        saved.drafts[0].lead_id = Some("lead-a".into());
        saved.drafts[0].simulated_at = Some("2026-12-02T15:00:00.000Z".into());
        saved
            .drafts
            .push(batch(DraftState::Parked).drafts.remove(0));
        let exported = crate::receipt::rehearsal(&saved)?;
        assert_eq!(exported["mode"], "simulation");
        assert_eq!(exported["outcomes"].as_array().unwrap().len(), 1);
        assert_eq!(exported["outcomes"][0]["lead_id"], "lead-a");
        assert_eq!(
            exported["outcomes"][0]["simulated_at"],
            "2026-12-02T15:00:00.000Z"
        );
        saved.drafts[1].state = DraftState::Sending;
        assert!(crate::receipt::rehearsal(&saved).is_err());
        Ok(())
    }

    #[test]
    fn blocks_duplicate_edited_recipients_before_sending() -> StorageResult<()> {
        let directory = tempfile::tempdir()?;
        let store = Store::open(&directory.path().join("outreach.sqlite3"))?;
        let mut approved = batch(DraftState::Approved);
        let mut other = approved.drafts[0].clone();
        other.id = 2;
        other.to = " SAMPLE@EXAMPLE.ORG ".into();
        approved.drafts.push(other);
        store.save(0, &approved)?;

        let mut pending = approved.clone();
        for draft in &mut pending.drafts {
            draft.state = DraftState::Sending;
        }
        assert!(store
            .save(1, &pending)
            .unwrap_err()
            .to_string()
            .contains("Duplicate recipient"));
        assert_eq!(store.load()?.unwrap().batch, approved);
        pending.drafts[1].to = "other@example.org".into();
        assert_eq!(store.save(1, &pending)?, 2);
        Ok(())
    }

    #[test]
    fn journals_live_acceptance_and_blocks_uncertain_resends() -> StorageResult<()> {
        use live::Outcome;
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut batch = batch(DraftState::Approved);
        batch.batch_id = Some("live-fixture".into());
        batch.campaign_id = Some("research".into());
        batch.drafts[0].lead_id = Some("lead-a".into());
        let mut second = batch.drafts[0].clone();
        second.id = 2;
        second.lead_id = Some("lead-b".into());
        second.to = "other@example.org".into();
        batch.drafts.push(second);
        let mut third = batch.drafts[0].clone();
        third.id = 3;
        third.lead_id = Some("lead-c".into());
        third.to = "third@example.org".into();
        batch.drafts.push(third);
        store.save(0, &batch)?;
        let saved = store.load()?.unwrap();
        let report = store.send_approved(saved, "sender@example.org", |draft| {
            assert_eq!(draft.state, DraftState::NeedsCheck);
            match draft.id {
                1 => Outcome::Accepted("gmail-test-id".into(), Some("thread-test-id".into())),
                2 => Outcome::Uncertain,
                _ => panic!("Sending should have paused"),
            }
        })?;
        assert_eq!((report.accepted, report.uncertain), (1, 1));

        let mut saved = store.load()?.unwrap();
        assert_eq!(saved.batch.drafts[0].state, DraftState::Sent);
        assert_eq!(saved.batch.drafts[1].state, DraftState::NeedsCheck);
        assert_eq!(saved.batch.drafts[2].state, DraftState::Approved);
        let (id, time): (String, String) = store.0.query_row(
            "SELECT gmail_id, accepted_at FROM live_attempts WHERE outcome = 'accepted'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(id, "gmail-test-id");
        assert!(time.ends_with('Z'));
        saved.batch.drafts[1].state = DraftState::Approved;
        assert!(store
            .send_approved(saved, "sender@example.org", |_| panic!("must not resend"))
            .is_err());
        Ok(())
    }

    #[test]
    fn keeps_history_and_prevents_duplicate_followups() -> StorageResult<()> {
        use live::Outcome;
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut fixture = batch(DraftState::Approved);
        fixture.batch_id = Some("history-test".into());
        fixture.campaign_id = Some("research".into());
        fixture.drafts[0].lead_id = Some("lead-1".into());
        store.save(0, &fixture)?;
        store.send_approved(store.load()?.unwrap(), "sender@example.org", |_| {
            Outcome::Accepted("gmail-original".into(), Some("gmail-thread".into()))
        })?;
        let history = store.sent_history()?;
        let original = &history[0];
        assert_eq!(original.body.as_deref(), Some("Edited body"));
        assert_eq!(original.thread_id.as_deref(), Some("gmail-thread"));
        assert_eq!(
            original.message_id.as_deref(),
            Some(live::wire_id("sender@example.org", "history-test", "lead-1").as_str())
        );
        assert!(store
            .send_followup(original.id, "First try", || Outcome::Rejected(
                "Not accepted".into()
            ))
            .is_err());
        assert_eq!(
            store.send_followup(original.id, "Retry", || Outcome::Accepted(
                "gmail-reply".into(),
                Some("gmail-thread".into())
            ))?,
            "gmail-reply"
        );
        assert!(store
            .send_followup(original.id, "Duplicate", || panic!("should not resend"))
            .is_err());
        let refreshed = store.sent_history()?;
        assert_eq!(refreshed[0].followup_outcome.as_deref(), Some("accepted"));
        assert_eq!(refreshed[0].followup_body.as_deref(), Some("Retry"));
        Ok(())
    }
}
