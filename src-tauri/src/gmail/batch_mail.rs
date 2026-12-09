use std::collections::HashMap;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use lettre::{message::header::ContentType, Message};
use reqwest::blocking::Client;
use tauri::{AppHandle, Manager};

use super::{config_path, credentials, oauth, AccountOperation};
use crate::storage::{
    live::{Outcome, Report},
    Draft, DraftState, Store,
};

fn message(sender: &str, draft: &Draft) -> Result<String, String> {
    if draft.subject.trim().is_empty()
        || draft.subject.chars().any(char::is_control)
        || draft.body.trim().is_empty()
        || draft.body.contains('\0')
        || !crate::import::valid_source(&draft.contact)
        || !crate::import::valid_source(&draft.source)
    {
        return Err(format!(
            "Review the subject, body, and sources for draft {}.",
            draft.id
        ));
    }
    let mailbox = |address: &str| {
        let address = address.trim();
        if !crate::import::valid_email(address) {
            return Err("Use one plain email address per recipient.".to_string());
        }
        let address = address
            .parse::<lettre::Address>()
            .map_err(|_| "Invalid address.".to_string())?;
        Ok(lettre::message::Mailbox::new(None, address))
    };
    let mail = Message::builder()
        .from(mailbox(sender)?)
        .to(mailbox(&draft.to)?)
        .subject(&draft.subject)
        .header(ContentType::TEXT_PLAIN)
        .body(draft.body.clone())
        .map_err(|_| "The email could not be encoded.".to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(mail.formatted()))
}

fn deliver(client: &Client, access: &str, raw: &str) -> Outcome {
    let Ok(response) = client
        .post(super::test_mail::SEND_URL)
        .bearer_auth(access)
        .json(&serde_json::json!({ "raw": raw }))
        .send()
    else {
        return Outcome::Uncertain;
    };
    let status = response.status();
    if status.is_server_error() || status.as_u16() == 408 {
        return Outcome::Uncertain;
    }
    if !status.is_success() {
        return Outcome::Rejected(format!(
            "Gmail rejected this email (HTTP {}). Remaining drafts were left approved.",
            status.as_u16()
        ));
    }
    match response.json::<super::test_mail::Accepted>() {
        Ok(accepted) if !accepted.id.is_empty() => Outcome::Accepted(accepted.id),
        _ => Outcome::Uncertain,
    }
}

#[tauri::command]
pub(crate) async fn gmail_send_approved(
    app: AppHandle,
    expected_email: String,
    revision: i64,
) -> Result<Report, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = app.state::<AccountOperation>();
        let _lock = guard
            .0
            .try_lock()
            .map_err(|_| "Another Gmail operation is in progress.".to_string())?;
        let client = oauth::DesktopClient::read(&config_path(&app)?)?;
        let account = credentials::read(&app.config().identifier)?
            .ok_or("Connect Gmail before sending a live batch.")?;
        if account.email != expected_email {
            return Err("The Gmail account changed. Review the sender again.".into());
        }
        let path = app.state::<crate::DatabasePath>();
        let mut store = Store::open(&path.0).map_err(|error| error.to_string())?;
        let saved = store
            .load()
            .map_err(|error| error.to_string())?
            .filter(|saved| saved.revision == revision && saved.batch.batch_id.is_some())
            .ok_or(
                "The batch changed or is a sample batch. Reload and review it before sending.",
            )?;
        let prepared = saved
            .batch
            .drafts
            .iter()
            .filter(|draft| draft.state == DraftState::Approved)
            .map(|draft| Ok((draft.id, message(&account.email, draft)?)))
            .collect::<Result<HashMap<_, _>, String>>()?;
        let (session, access) = client.verified_session(&account)?;
        store
            .send_approved(saved, &account.email.to_ascii_lowercase(), |draft| {
                deliver(&session, &access, &prepared[&draft.id])
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| {
        "The live send was interrupted. Check the saved outcomes and Gmail Sent.".to_string()
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_one_email_without_internal_notes() {
        let mut draft: Draft = serde_json::from_value(serde_json::json!({
            "id": 1, "name": "Recipient", "organization": "Lab", "campaign": "research",
            "to": "recipient@example.org", "subject": "Research question",
            "body": "Hello, I have a question about your method.",
            "contact": "https://example.org/contact", "source": "https://example.org/project",
            "research_note": "INTERNAL RESEARCH", "credential_note": "INTERNAL CREDENTIAL",
            "state": "Approved", "attempts": 0
        }))
        .unwrap();
        let encoded = message("sender@example.org", &draft).unwrap();
        let raw = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).unwrap()).unwrap();
        assert!(raw.contains("From: sender@example.org\r\n"));
        assert!(raw.contains("To: recipient@example.org\r\n"));
        assert!(raw.contains("I have a question about your method."));
        assert!(!raw.contains("INTERNAL"));
        draft.to = "recipient@example.org,other@example.org".into();
        assert!(message("sender@example.org", &draft).is_err());
    }
}
