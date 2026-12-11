use super::*;

#[derive(Serialize)]
pub(crate) struct Report {
    pub accepted: usize,
    pub rejected: usize,
    pub uncertain: usize,
}

pub(crate) enum Outcome {
    Accepted(String, Option<String>),
    Rejected(String),
    Uncertain,
}

pub(crate) fn wire_id(sender: &str, batch: &str, lead: &str) -> String {
    let digest = ring::digest::digest(
        &ring::digest::SHA256,
        format!("{sender}\0{batch}\0{lead}").as_bytes(),
    );
    let hex: String = digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("<{hex}@outreach-sender.local>")
}

impl Store {
    pub(crate) fn blocked_recipients(&self) -> StorageResult<Vec<serde_json::Value>> {
        let mut statement = self.0.prepare(
            "SELECT lead_id, recipient FROM live_attempts WHERE outcome != 'rejected'
             UNION SELECT lead_id, recipient FROM scheduled_outreach WHERE state = 'queued'",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(serde_json::json!({
                "lead_id": row.get::<_, String>(0)?,
                "to": row.get::<_, String>(1)?,
            }))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(crate) fn send_approved(
        &mut self,
        mut saved: SavedBatch,
        sender: &str,
        mut send: impl FnMut(&Draft) -> Outcome,
    ) -> StorageResult<Report> {
        let batch_id = saved
            .batch
            .batch_id
            .clone()
            .ok_or("Import a batch before sending live email.")?;
        let campaign = saved
            .batch
            .campaign_id
            .clone()
            .ok_or("The batch has no campaign ID.")?;
        let mut report = Report {
            accepted: 0,
            rejected: 0,
            uncertain: 0,
        };
        let mut pending = Vec::new();
        for (index, draft) in saved.batch.drafts.iter().enumerate() {
            if draft.state == DraftState::Approved {
                let lead = draft
                    .lead_id
                    .as_deref()
                    .ok_or("An approved draft has no lead ID.")?;
                pending.push((index, lead.to_owned(), draft.to.trim().to_ascii_lowercase()));
            }
        }
        if pending.is_empty() {
            return Err("There are no approved drafts.".into());
        }
        for (index, lead, address) in &pending {
            if pending.iter().any(|(other, other_lead, other_address)| {
                other != index && (other_lead == lead || other_address == address)
            }) || has_live_attempt(&self.0, sender, Some(&campaign), lead, address)?
                || Self::has_scheduled(&self.0, sender, lead, address)?
            {
                return Err(format!("Duplicate or unresolved live send for {address}.").into());
            }
        }

        for (index, lead, address) in pending {
            let tx = self
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            if Self::has_scheduled(&tx, sender, &lead, &address)? {
                return Err(format!("This recipient is already scheduled: {address}.").into());
            }
            let draft = &mut saved.batch.drafts[index];
            let attempt = reserve_attempt(&tx, &batch_id, &campaign, sender, draft)?;
            saved.batch.receipt = true;
            saved.revision = Self::write_batch(&tx, saved.revision, &saved.batch)?;
            tx.commit()?;

            let outcome = send(&saved.batch.drafts[index]);
            if matches!(outcome, Outcome::Uncertain) {
                report.uncertain += 1;
                break;
            }
            let tx = self
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let draft = &mut saved.batch.drafts[index];
            match &outcome {
                Outcome::Accepted(..) => report.accepted += 1,
                Outcome::Rejected(_) => report.rejected += 1,
                Outcome::Uncertain => unreachable!(),
            }
            record_attempt(&tx, attempt, draft, outcome)?;
            let final_state = draft.state.clone();
            let final_result = draft.live_result.clone();
            // Keep the receipt even if another window switched batches during delivery.
            match Self::write_batch(&tx, saved.revision, &saved.batch) {
                Ok(revision) => saved.revision = revision,
                Err(error) => {
                    if saved.batch.batch_id.is_some() {
                        let payload: Option<String> = tx
                            .query_row(
                                "SELECT payload FROM archived_batches WHERE batch_id = ?1",
                                [&batch_id],
                                |row| row.get(0),
                            )
                            .optional()?;
                        if let Some(payload) = payload {
                            let mut archived: Batch = serde_json::from_str(&payload)?;
                            if let Some(target) = archived
                                .drafts
                                .iter_mut()
                                .find(|item| item.lead_id.as_deref() == Some(&lead))
                            {
                                target.state = final_state;
                                target.live_result = final_result;
                            }
                            tx.execute(
                                "UPDATE archived_batches SET payload = ?1 WHERE batch_id = ?2",
                                params![serde_json::to_string(&archived)?, batch_id],
                            )?;
                        }
                    }
                    tx.commit()?;
                    return Err(error);
                }
            }
            tx.commit()?;
            if report.rejected > 0 {
                break;
            }
        }
        Ok(report)
    }
}

pub(super) fn has_live_attempt(
    connection: &Connection,
    sender: &str,
    campaign: Option<&str>,
    lead: &str,
    address: &str,
) -> StorageResult<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM live_attempts WHERE sender = ?1
          AND (?2 IS NULL OR campaign_id = ?2)
          AND (lead_id = ?3 OR recipient = ?4) AND outcome != 'rejected')",
        params![sender, campaign, lead, address],
        |row| row.get(0),
    )?)
}

pub(super) fn reserve_attempt(
    connection: &Connection,
    batch: &str,
    campaign: &str,
    sender: &str,
    draft: &mut Draft,
) -> StorageResult<i64> {
    let lead = draft.lead_id.as_deref().ok_or("Missing lead ID.")?;
    let address = draft.to.trim().to_ascii_lowercase();
    if has_live_attempt(connection, sender, Some(campaign), lead, &address)? {
        return Err(format!("Duplicate or unresolved live send for {address}.").into());
    }
    connection.execute(
        "INSERT INTO live_attempts (batch_id, campaign_id, lead_id, sender, recipient, outcome)
         VALUES (?1, ?2, ?3, ?4, ?5, 'uncertain')",
        params![batch, campaign, lead, sender, address],
    )?;
    let attempt = connection.last_insert_rowid();
    connection.execute(
        "INSERT INTO sent_details (attempt_id, subject, body, message_id) VALUES (?1, ?2, ?3, ?4)",
        params![
            attempt,
            draft.subject,
            draft.body,
            wire_id(sender, batch, lead)
        ],
    )?;
    draft.state = DraftState::NeedsCheck;
    draft.live_result = Some(
        "Gmail outcome is uncertain. Check Gmail Sent before taking any further action.".into(),
    );
    Ok(attempt)
}

pub(super) fn record_attempt(
    connection: &Connection,
    attempt: i64,
    draft: &mut Draft,
    outcome: Outcome,
) -> StorageResult<()> {
    match outcome {
        Outcome::Accepted(message_id, thread_id) => {
            connection.execute(
                "UPDATE sent_details SET thread_id = ?1 WHERE attempt_id = ?2",
                params![thread_id, attempt],
            )?;
            connection.execute(
                "UPDATE live_attempts SET outcome = 'accepted', gmail_id = ?1,
                 accepted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?2",
                params![message_id, attempt],
            )?;
            draft.state = DraftState::Sent;
            draft.live_result = Some(
                "Gmail accepted this email. Its receipt is available to Tracker Project.".into(),
            );
        }
        Outcome::Rejected(reason) => {
            connection.execute(
                "UPDATE live_attempts SET outcome = 'rejected' WHERE id = ?1",
                [attempt],
            )?;
            draft.state = DraftState::Approved;
            draft.live_result = Some(reason);
        }
        Outcome::Uncertain => {}
    }
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct SentEntry {
    pub id: i64,
    pub sender: String,
    pub recipient: String,
    pub gmail_id: String,
    pub accepted_at: String,
    pub subject: Option<String>,
    pub body: Option<String>,
    pub message_id: Option<String>,
    pub thread_id: Option<String>,
    pub followup_outcome: Option<String>,
    pub followup_accepted_at: Option<String>,
    pub followup_body: Option<String>,
}

impl Store {
    pub(crate) fn sent_history(&self) -> StorageResult<Vec<SentEntry>> {
        let mut statement = self.0.prepare(
            "SELECT a.id, a.sender, a.recipient, a.gmail_id, a.accepted_at,
                d.subject, d.body, d.message_id, d.thread_id, f.outcome, f.accepted_at, f.body
             FROM live_attempts a
             LEFT JOIN sent_details d ON d.attempt_id = a.id
             LEFT JOIN followup_attempts f ON f.id = (
                SELECT MAX(id) FROM followup_attempts WHERE initial_id = a.id
             )
             WHERE a.outcome = 'accepted' ORDER BY a.accepted_at DESC, a.id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(SentEntry {
                id: row.get(0)?,
                sender: row.get(1)?,
                recipient: row.get(2)?,
                gmail_id: row.get(3)?,
                accepted_at: row.get(4)?,
                subject: row.get(5)?,
                body: row.get(6)?,
                message_id: row.get(7)?,
                thread_id: row.get(8)?,
                followup_outcome: row.get(9)?,
                followup_accepted_at: row.get(10)?,
                followup_body: row.get(11)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub(crate) fn send_followup(
        &mut self,
        initial_id: i64,
        body: &str,
        send: impl FnOnce() -> Outcome,
    ) -> StorageResult<String> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let eligible: bool = tx.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM live_attempts a JOIN sent_details d ON d.attempt_id = a.id
                WHERE a.id = ?1 AND a.outcome = 'accepted'
                  AND d.thread_id IS NOT NULL AND d.thread_id != ''
                  AND NOT EXISTS (SELECT 1 FROM followup_attempts f
                    WHERE f.initial_id = a.id AND f.outcome != 'rejected')
            )",
            [initial_id],
            |row| row.get(0),
        )?;
        if !eligible {
            return Err(
                "This follow-up is already sent, uncertain, or missing Gmail thread information."
                    .into(),
            );
        }
        tx.execute(
            "INSERT INTO followup_attempts (initial_id, body, outcome) VALUES (?1, ?2, 'uncertain')",
            params![initial_id, body],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        match send() {
            Outcome::Accepted(gmail_id, _) => {
                self.0.execute(
                    "UPDATE followup_attempts SET outcome = 'accepted', gmail_id = ?1,
                     accepted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?2",
                    params![gmail_id, id],
                )?;
                Ok(gmail_id)
            }
            Outcome::Rejected(error) => {
                self.0.execute(
                    "UPDATE followup_attempts SET outcome = 'rejected' WHERE id = ?1",
                    [id],
                )?;
                Err(error.into())
            }
            Outcome::Uncertain => Err(
                "Gmail's result is uncertain. Check Gmail Sent before any further follow-up."
                    .into(),
            ),
        }
    }
}
