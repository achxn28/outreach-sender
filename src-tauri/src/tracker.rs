use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::storage::{Batch, StorageResult};

#[derive(Deserialize)]
struct Opportunity {
    id: String,
    contact_email: String,
    status: String,
    archived_at: String,
}

#[derive(Deserialize)]
struct Activity {
    opportunity_id: String,
    activity_type: String,
    occurred_at: String,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum MatchStatus {
    Matched,
    Unmatched,
    Ambiguous,
    Archived,
    Contacted,
    ReviewHistory,
}

#[derive(Serialize)]
pub(crate) struct LeadCheck {
    lead_id: Option<String>,
    opportunity_ids: Vec<String>,
    status: MatchStatus,
    last_outreach_at: Option<String>,
}

pub(crate) fn check(
    batch: &Batch,
    opportunities: &Path,
    activities: &Path,
) -> StorageResult<Vec<LeadCheck>> {
    let mut by_address: HashMap<String, Vec<Opportunity>> = HashMap::new();
    let mut opportunities = csv::Reader::from_path(opportunities)?;
    require_headers(
        &mut opportunities,
        &["id", "contact_email", "status", "archived_at"],
    )?;
    for row in opportunities.deserialize::<Opportunity>() {
        let row = row?;
        let address = export_address_key(&row.contact_email);
        if !address.is_empty() {
            by_address.entry(address).or_default().push(row);
        }
    }

    let mut history: HashMap<String, String> = HashMap::new();
    let mut activities = csv::Reader::from_path(activities)?;
    require_headers(
        &mut activities,
        &["opportunity_id", "activity_type", "occurred_at"],
    )?;
    for row in activities.deserialize::<Activity>() {
        let row = row?;
        if matches!(
            row.activity_type.as_str(),
            "Initial email sent" | "Follow-up email sent"
        ) {
            let last = history.entry(row.opportunity_id).or_default();
            if row.occurred_at > *last {
                *last = row.occurred_at;
            }
        }
    }

    Ok(batch
        .drafts
        .iter()
        .map(|draft| {
            let matches = by_address
                .get(&draft.to.trim().to_ascii_lowercase())
                .map(Vec::as_slice)
                .unwrap_or_default();
            let last_outreach_at = matches
                .iter()
                .filter_map(|row| history.get(&row.id))
                .max()
                .cloned();
            let status = match matches {
                [] => MatchStatus::Unmatched,
                [_] if last_outreach_at.is_some() => MatchStatus::Contacted,
                [row] if !row.archived_at.is_empty() => MatchStatus::Archived,
                [row]
                    if !matches!(
                        row.status.as_str(),
                        "Saved" | "Researching" | "Ready for Outreach"
                    ) =>
                {
                    MatchStatus::ReviewHistory
                }
                [_] => MatchStatus::Matched,
                _ => MatchStatus::Ambiguous,
            };
            LeadCheck {
                lead_id: draft.lead_id.clone(),
                opportunity_ids: matches.iter().map(|row| row.id.clone()).collect(),
                status,
                last_outreach_at,
            }
        })
        .collect())
}

fn require_headers(reader: &mut csv::Reader<std::fs::File>, names: &[&str]) -> StorageResult<()> {
    let headers = reader.headers()?;
    for name in names {
        if !headers.iter().any(|column| column == *name) {
            return Err(format!("Tracker export is missing the {name} column.").into());
        }
    }
    Ok(())
}

fn export_address_key(value: &str) -> String {
    let value = value.trim();
    // Tracker prefixes spreadsheet formula-like cells, including + addresses.
    value
        .strip_prefix("'")
        .filter(|rest| rest.trim_start().starts_with(['=', '+', '-', '@']))
        .unwrap_or(value)
        .trim()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_exports_and_surfaces_uncertain_history() -> StorageResult<()> {
        let temp = tempfile::tempdir()?;
        let batch_path = temp.path().join("batch.json");
        let drafts = ["+ONE@example.org", "two@example.org", "three@example.org", "four@example.org", "five@example.org"]
            .iter().enumerate().map(|(index, address)| json!({
                "lead_id": format!("lead-{index}"), "name": "Example Recipient", "organization": "Demo",
                "to": address, "subject": "Sample", "body": "Sample text",
                "contact": "https://example.org/contact", "source": "https://example.org/work"
            })).collect::<Vec<_>>();
        std::fs::write(&batch_path, json!({
            "schema_version": 1, "batch_id": "demo-1", "campaign_id": "professors", "drafts": drafts
        }).to_string())?;
        let batch = crate::import::read(&batch_path)?;
        let opportunities = temp.path().join("opportunities.csv");
        let activities = temp.path().join("activities.csv");
        std::fs::write(
            &opportunities,
            concat!(
                "id,contact_email,status,archived_at,organization_name\r\n",
                "op-1,\"'  +one@example.org\",Ready for Outreach,,\"Lab, Inc.\"\r\n",
                "op-2,two@example.org,Researching,,Demo\r\n",
                "op-3,TWO@example.org,Researching,,Demo\r\n",
                "op-4,three@example.org,Contacted / Applied,,Demo\r\n",
                "op-5,five@example.org,Researching,2026-12-01,Demo\r\n"
            ),
        )?;
        std::fs::write(
            &activities,
            concat!(
                "opportunity_id,activity_type,occurred_at\r\n",
                "op-1,Initial email sent,2026-12-01T16:00:00.000Z\r\n",
                "op-1,Follow-up email sent,2026-12-02T16:00:00.000Z\r\n",
                "op-1,General note,2026-12-03T16:00:00.000Z\r\n"
            ),
        )?;
        let checked = check(&batch, &opportunities, &activities)?;
        assert_eq!(
            checked.iter().map(|lead| &lead.status).collect::<Vec<_>>(),
            vec![
                &MatchStatus::Contacted,
                &MatchStatus::Ambiguous,
                &MatchStatus::ReviewHistory,
                &MatchStatus::Unmatched,
                &MatchStatus::Archived,
            ]
        );
        assert_eq!(
            checked[0].last_outreach_at.as_deref(),
            Some("2026-12-02T16:00:00.000Z")
        );
        assert_eq!(checked[1].opportunity_ids, vec!["op-2", "op-3"]);
        Ok(())
    }
}
