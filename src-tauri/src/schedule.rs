use super::{live, *};

#[derive(Serialize)]
pub(crate) struct ScheduledEntry {
    pub id: i64,
    pub batch_id: String,
    pub sender: String,
    pub recipient: String,
    pub subject: String,
    pub due_at: i64,
    pub state: String,
    pub error: Option<String>,
}

pub(crate) struct DueEntry {
    pub id: i64,
    pub batch: String,
    pub campaign: String,
    pub sender: String,
    pub draft: Draft,
}

impl Store {
    pub(super) fn has_scheduled(
        connection: &Connection,
        sender: &str,
        lead: &str,
        address: &str,
    ) -> StorageResult<bool> {
        Ok(connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM scheduled_outreach WHERE sender = ?1
             AND (lead_id = ?2 OR recipient = ?3) AND state IN ('queued', 'needs_check'))",
            params![sender, lead, address],
            |row| row.get(0),
        )?)
    }

    pub(crate) fn schedule_approved(
        &mut self,
        revision: i64,
        sender: &str,
        due_at: i64,
        validate: impl Fn(&Draft) -> Result<(), String>,
    ) -> StorageResult<usize> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut saved = Self::load_batch(&tx)?
            .filter(|saved| saved.revision == revision)
            .ok_or("This batch changed. Reload and review it before scheduling.")?;
        let batch = saved
            .batch
            .batch_id
            .as_deref()
            .ok_or("Import a batch before scheduling.")?;
        let campaign = saved
            .batch
            .campaign_id
            .as_deref()
            .ok_or("The batch has no campaign ID.")?;
        let blocked: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM scheduled_outreach WHERE batch_id = ?1 AND state IN ('needs_check', 'failed'))",
            [batch], |row| row.get(0),
        )?;
        if blocked {
            return Err(
                "Review the previous scheduled outcome in Scheduled sends before scheduling again."
                    .into(),
            );
        }
        let mut count = 0;
        for draft in saved
            .batch
            .drafts
            .iter_mut()
            .filter(|draft| draft.state == DraftState::Approved)
        {
            validate(draft)?;
            let lead = draft.lead_id.as_deref().ok_or("Missing lead ID.")?;
            let address = draft.to.trim().to_ascii_lowercase();
            if Self::has_scheduled(&tx, sender, lead, &address)?
                || live::has_live_attempt(&tx, sender, None, lead, &address)?
            {
                return Err(format!(
                    "Already sent, scheduled, or awaiting a Gmail check: {address}."
                )
                .into());
            }
            tx.execute(
                "INSERT INTO scheduled_outreach
                    (batch_id, campaign_id, lead_id, sender, recipient, due_at, draft)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    batch,
                    campaign,
                    lead,
                    sender,
                    address,
                    due_at,
                    serde_json::to_string(draft)?
                ],
            )?;
            draft.state = DraftState::Scheduled;
            draft.live_result = Some("Scheduled. Manage this draft in Scheduled sends.".into());
            count += 1;
        }
        if count == 0 {
            return Err("There are no approved drafts to schedule.".into());
        }
        Self::write_batch(&tx, saved.revision, &saved.batch)?;
        tx.commit()?;
        Ok(count)
    }

    pub(crate) fn scheduled_entries(&self) -> StorageResult<Vec<ScheduledEntry>> {
        let mut query = self.0.prepare(
            "SELECT id, batch_id, sender, recipient, draft, due_at, state, error
             FROM scheduled_outreach WHERE state IN ('queued', 'needs_check', 'failed')
             ORDER BY CASE state WHEN 'queued' THEN 0 ELSE 1 END, due_at, id",
        )?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get::<_, String>(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })?;
        rows.map(|row| {
            let (id, batch_id, sender, recipient, draft, due_at, state, error) = row?;
            Ok(ScheduledEntry {
                id,
                batch_id,
                sender,
                recipient,
                due_at,
                state,
                error,
                subject: serde_json::from_str::<Draft>(&draft)?.subject,
            })
        })
        .collect()
    }

    pub(crate) fn cancel_scheduled(&mut self, id: i64) -> StorageResult<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (batch, payload): (String, String) = tx
            .query_row(
                "DELETE FROM scheduled_outreach WHERE id = ?1 AND state = 'queued'
             RETURNING batch_id, draft",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or("This scheduled email has already started or was canceled.")?;
        let mut draft: Draft = serde_json::from_str(&payload)?;
        draft.state = DraftState::Review;
        draft.live_result = None;
        Self::update_saved_outcome(&tx, &batch, &draft)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn dismiss_schedule_error(&self, id: i64) -> StorageResult<()> {
        if self.0.execute(
            "DELETE FROM scheduled_outreach WHERE id = ?1 AND state IN ('failed', 'needs_check')
              AND NOT EXISTS (
                SELECT 1 FROM scheduled_outreach AS remaining
                WHERE remaining.batch_id = scheduled_outreach.batch_id AND remaining.state = 'queued'
              )",
            [id],
        )? == 0 {
            return Err("Cancel the remaining scheduled messages in this batch before dismissing the error.".into());
        }
        Ok(())
    }

    pub(crate) fn defer_overdue(&self, now: i64, until: i64) -> StorageResult<()> {
        self.0.execute(
            "UPDATE scheduled_outreach SET due_at = ?2 WHERE state = 'queued' AND due_at <= ?1",
            params![now, until],
        )?;
        Ok(())
    }

    pub(crate) fn next_due(&self, now: i64) -> StorageResult<Option<DueEntry>> {
        let data = self.0.query_row(
            "SELECT queued.id, queued.batch_id, queued.campaign_id, queued.sender, queued.draft
             FROM scheduled_outreach AS queued WHERE queued.state = 'queued' AND queued.due_at <= ?1
               AND NOT EXISTS (
                 SELECT 1 FROM scheduled_outreach AS problem
                 WHERE problem.batch_id = queued.batch_id AND problem.state IN ('needs_check', 'failed')
               )
             ORDER BY queued.due_at, queued.id LIMIT 1",
            [now], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get::<_, String>(4)?)),
        ).optional()?;
        data.map(|(id, batch, campaign, sender, draft)| {
            Ok(DueEntry {
                id,
                batch,
                campaign,
                sender,
                draft: serde_json::from_str(&draft)?,
            })
        })
        .transpose()
    }

    pub(crate) fn scheduled_error(&self, id: i64, error: &str) -> StorageResult<()> {
        self.0.execute(
            "UPDATE scheduled_outreach SET error = ?2 WHERE id = ?1 AND state = 'queued'",
            params![id, error],
        )?;
        Ok(())
    }

    pub(crate) fn deliver_scheduled(
        &mut self,
        entry: &DueEntry,
        now: i64,
        send: impl FnOnce() -> live::Outcome,
    ) -> StorageResult<bool> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if Self::load_batch(&tx)?.is_some_and(|saved| {
            saved.batch.batch_id.as_deref() == Some(&entry.batch)
                && saved
                    .batch
                    .drafts
                    .iter()
                    .any(|draft| draft.state == DraftState::Sending)
        }) {
            return Ok(false);
        }
        let reserved = tx.execute(
            "UPDATE scheduled_outreach
             SET state = 'needs_check', error = 'Check Gmail Sent before any retry.'
             WHERE id = ?1 AND state = 'queued' AND due_at <= ?2
               AND NOT EXISTS (
                 SELECT 1 FROM scheduled_outreach AS problem
                 WHERE problem.batch_id = scheduled_outreach.batch_id
                   AND problem.state IN ('needs_check', 'failed')
               )",
            params![entry.id, now],
        )?;
        if reserved == 0 {
            return Ok(true);
        }
        let mut draft = entry.draft.clone();
        let lead = draft.lead_id.as_deref().ok_or("Missing lead ID.")?;
        let address = draft.to.trim().to_ascii_lowercase();
        if live::has_live_attempt(&tx, &entry.sender, None, lead, &address)? {
            let error = "A live Gmail attempt already exists. Check Gmail Sent.";
            tx.execute(
                "UPDATE scheduled_outreach SET error = ?2 WHERE id = ?1",
                params![entry.id, error],
            )?;
            draft.state = DraftState::NeedsCheck;
            draft.live_result = Some(error.into());
            Self::update_saved_outcome(&tx, &entry.batch, &draft)?;
            tx.commit()?;
            return Ok(true);
        }
        let attempt = live::reserve_attempt(
            &tx,
            &entry.batch,
            &entry.campaign,
            &entry.sender,
            &mut draft,
        )?;
        Self::update_saved_outcome(&tx, &entry.batch, &draft)?;
        tx.commit()?;

        let outcome = send();
        if matches!(outcome, live::Outcome::Uncertain) {
            return Ok(true);
        }

        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rejected = matches!(outcome, live::Outcome::Rejected(_));
        live::record_attempt(&tx, attempt, &mut draft, outcome)?;
        if rejected {
            tx.execute(
                "UPDATE scheduled_outreach SET state = 'failed', error = ?2 WHERE id = ?1",
                params![entry.id, draft.live_result],
            )?;
        } else {
            tx.execute("DELETE FROM scheduled_outreach WHERE id = ?1", [entry.id])?;
        }
        Self::update_saved_outcome(&tx, &entry.batch, &draft)?;
        tx.commit()?;
        Ok(true)
    }

    pub(super) fn update_saved_outcome(
        connection: &Connection,
        batch: &str,
        draft: &Draft,
    ) -> StorageResult<()> {
        let update = |batch: &mut Batch| {
            if let Some(target) = batch
                .drafts
                .iter_mut()
                .find(|target| target.lead_id == draft.lead_id)
            {
                target.state = draft.state.clone();
                target.live_result = draft.live_result.clone();
                batch.receipt |= matches!(draft.state, DraftState::NeedsCheck | DraftState::Sent);
            }
        };
        if let Some(mut active) = Self::load_batch(connection)?
            .filter(|saved| saved.batch.batch_id.as_deref() == Some(batch))
        {
            update(&mut active.batch);
            Self::write_batch(connection, active.revision, &active.batch)?;
        } else if let Some(payload) = connection
            .query_row(
                "SELECT payload FROM archived_batches WHERE batch_id = ?1",
                [batch],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            let mut archived = serde_json::from_str(&payload)?;
            update(&mut archived);
            connection.execute(
                "UPDATE archived_batches SET payload = ?1 WHERE batch_id = ?2",
                params![serde_json::to_string(&archived)?, batch],
            )?;
        }
        Ok(())
    }
}
