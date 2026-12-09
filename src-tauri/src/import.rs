use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use tauri::Url;

use crate::storage::{Batch, Draft, DraftState, StorageResult};

const MAX_BATCH_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputBatch {
    schema_version: u32,
    batch_id: String,
    campaign_id: String,
    drafts: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputDraft {
    lead_id: String,
    name: String,
    organization: String,
    to: String,
    subject: String,
    body: String,
    contact: String,
    source: String,
    research_note: Option<String>,
    credential_note: Option<String>,
}

pub(crate) fn read(path: &Path) -> StorageResult<Batch> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BATCH_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BATCH_BYTES {
        return Err("Batch file exceeds 256 KiB.".into());
    }
    parse(&bytes)
}

fn parse(bytes: &[u8]) -> StorageResult<Batch> {
    let input: InputBatch = serde_json::from_slice(bytes)?;
    if input.schema_version != 1 {
        return Err("Unsupported schema_version. Use 1.".into());
    }
    if !valid_id(&input.batch_id) || !valid_id(&input.campaign_id) {
        return Err(
            "Batch and campaign IDs must use 1–100 letters, digits, dots, dashes or underscores."
                .into(),
        );
    }
    if !(1..=10).contains(&input.drafts.len()) {
        return Err("Include 1–10 drafts.".into());
    }

    let mut leads = HashSet::new();
    let mut recipients = HashSet::new();
    let mut drafts = Vec::new();
    let mut errors = Vec::new();
    for (index, value) in input.drafts.into_iter().enumerate() {
        let result = (|| -> StorageResult<Draft> {
            let row: InputDraft = serde_json::from_value(value)?;
            let to = row.to.trim();
            if !valid_id(&row.lead_id) {
                return Err("Invalid lead_id.".into());
            }
            if !valid_email(to) {
                return Err("Provide one valid recipient address.".into());
            }
            if [&row.name, &row.organization, &row.subject]
                .iter()
                .any(|value| value.trim().is_empty() || value.chars().any(char::is_control))
                || row.body.trim().is_empty()
                || row.body.contains('\0')
            {
                return Err("Provide a name, organization, subject and body.".into());
            }
            if !valid_source(&row.contact) || !valid_source(&row.source) {
                return Err("Contact and source must be HTTPS links.".into());
            }
            if !leads.insert(row.lead_id.clone()) || !recipients.insert(to.to_ascii_lowercase()) {
                return Err("Duplicate lead ID or recipient in this batch.".into());
            }
            Ok(Draft {
                id: index as u32 + 1,
                lead_id: Some(row.lead_id),
                name: row.name,
                organization: row.organization,
                campaign: input.campaign_id.clone(),
                to: to.into(),
                subject: row.subject,
                body: row.body,
                contact: row.contact,
                source: row.source,
                research_note: row.research_note,
                credential_note: row.credential_note,
                state: DraftState::Review,
                attempts: 0,
                simulated_at: None,
                live_result: None,
            })
        })();
        match result {
            Ok(draft) => drafts.push(draft),
            Err(error) => errors.push(format!("Draft {}: {error}", index + 1)),
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }
    Ok(Batch {
        drafts,
        batch_id: Some(input.batch_id),
        campaign_id: Some(input.campaign_id),
        receipt: false,
    })
}

fn valid_id(value: &str) -> bool {
    (1..=100).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

pub(crate) fn valid_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain
            .split_once('.')
            .is_some_and(|(first, rest)| !first.is_empty() && !rest.is_empty())
        && !value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ",;<>".contains(ch))
}

pub(crate) fn valid_source(value: &str) -> bool {
    !value.chars().any(char::is_control)
        && Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input() -> serde_json::Value {
        json!({
            "schema_version": 1,
            "batch_id": "sample-run",
            "campaign_id": "professor",
            "drafts": [{
                "lead_id": "lead-a",
                "name": "Sample Lead",
                "organization": "Sample Lab",
                "to": "lead@example.org",
                "subject": "Summer 2027",
                "body": "Hello,\n\nI read about your sample project.",
                "contact": "https://example.org/contact",
                "source": "https://example.org/project",
                "research_note": "Visible project result",
                "credential_note": "Feature I built"
            }]
        })
    }

    #[test]
    fn imports_drafts_for_review() {
        let batch = parse(&serde_json::to_vec(&input()).unwrap()).unwrap();
        assert_eq!(batch.campaign_id.as_deref(), Some("professor"));
        assert_eq!(batch.drafts[0].lead_id.as_deref(), Some("lead-a"));
        assert_eq!(batch.drafts[0].state, DraftState::Review);
        assert_eq!(batch.drafts[0].attempts, 0);
        assert_eq!(
            batch.drafts[0].research_note.as_deref(),
            Some("Visible project result")
        );
        assert_eq!(
            batch.drafts[0].credential_note.as_deref(),
            Some("Feature I built")
        );
        assert!(!batch.drafts[0].body.contains("Feature I built"));
    }

    #[test]
    fn reports_duplicate_and_invalid_rows() {
        let mut batch = input();
        let duplicate = batch["drafts"][0].clone();
        let mut invalid = duplicate.clone();
        invalid["source"] = json!("file:///private/example");
        batch["drafts"]
            .as_array_mut()
            .unwrap()
            .extend([duplicate, invalid]);

        let error = parse(&serde_json::to_vec(&batch).unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.contains("Draft 2: Duplicate"));
        assert!(error.contains("Draft 3: Contact and source"));
    }
}
