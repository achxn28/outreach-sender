use serde_json::{json, Value};

use crate::storage::{Batch, DraftState, StorageResult};

pub(crate) fn rehearsal(batch: &Batch) -> StorageResult<Value> {
    let batch_id = batch
        .batch_id
        .as_deref()
        .ok_or("Import a batch before exporting a receipt.")?;
    if !batch.receipt
        || batch
            .drafts
            .iter()
            .any(|draft| draft.state == DraftState::Sending)
    {
        return Err("Wait for the batch to finish before exporting its receipt.".into());
    }

    let outcomes: Vec<_> = batch
        .drafts
        .iter()
        .filter(|draft| {
            draft.live_result.is_none()
                && matches!(
                    draft.state,
                    DraftState::Sent | DraftState::Failed | DraftState::NeedsCheck
                )
        })
        .map(|draft| {
            json!({
                "lead_id": draft.lead_id,
                "recipient": draft.to,
                "outcome": draft.state,
                "attempts": draft.attempts,
                "simulated_at": draft.simulated_at
            })
        })
        .collect();

    Ok(json!({
        "schema_version": 1,
        "mode": "simulation",
        "batch_id": batch_id,
        "campaign_id": batch.campaign_id,
        "outcomes": outcomes
    }))
}
