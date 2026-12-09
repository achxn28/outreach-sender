use super::*;

#[derive(Serialize)]
pub(crate) struct Report {
    pub accepted: usize,
    pub rejected: usize,
    pub uncertain: usize,
}

pub(crate) enum Outcome {
    Accepted(String),
    Rejected(String),
    Uncertain,
}

impl Store {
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
            }) || self.has_live_attempt(sender, &campaign, lead, address)?
            {
                return Err(format!("Duplicate or unresolved live send for {address}.").into());
            }
        }

        for (index, lead, address) in pending {
            let tx = self
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let existing: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM live_attempts WHERE sender = ?1 AND campaign_id = ?2
                    AND (lead_id = ?3 OR recipient = ?4) AND outcome != 'rejected')",
                params![sender, campaign, lead, address],
                |row| row.get(0),
            )?;
            if existing {
                return Err(format!("Duplicate or unresolved live send for {address}.").into());
            }
            tx.execute(
                "INSERT INTO live_attempts (batch_id, campaign_id, lead_id, sender, recipient, outcome)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'uncertain')",
                params![batch_id, campaign, lead, sender, address],
            )?;
            let attempt = tx.last_insert_rowid();
            saved.batch.receipt = true;
            saved.batch.drafts[index].state = DraftState::NeedsCheck;
            saved.batch.drafts[index].live_result = Some(
                "Gmail outcome is uncertain. Check Gmail Sent before taking any further action."
                    .into(),
            );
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
            match outcome {
                Outcome::Accepted(message_id) => {
                    tx.execute(
                        "UPDATE live_attempts SET outcome = 'accepted', gmail_id = ?1,
                         accepted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?2",
                        params![message_id, attempt],
                    )?;
                    draft.state = DraftState::Sent;
                    draft.live_result = Some(
                        "Gmail accepted this email. Its receipt is available to Tracker Project."
                            .into(),
                    );
                    report.accepted += 1;
                }
                Outcome::Rejected(reason) => {
                    tx.execute(
                        "UPDATE live_attempts SET outcome = 'rejected' WHERE id = ?1",
                        [attempt],
                    )?;
                    draft.state = DraftState::Approved;
                    draft.live_result = Some(reason);
                    report.rejected += 1;
                }
                Outcome::Uncertain => unreachable!(),
            }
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

    fn has_live_attempt(
        &self,
        sender: &str,
        campaign: &str,
        lead: &str,
        address: &str,
    ) -> StorageResult<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM live_attempts WHERE sender = ?1 AND campaign_id = ?2
              AND (lead_id = ?3 OR recipient = ?4) AND outcome != 'rejected')",
            params![sender, campaign, lead, address],
            |row| row.get(0),
        )?)
    }
}
