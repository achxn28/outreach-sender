use tauri::{AppHandle, Manager};

use super::{batch_mail, config_path, credentials, oauth, AccountOperation};
use crate::{
    storage::{live::SentEntry, Store},
    DatabasePath,
};

#[tauri::command]
pub(crate) fn gmail_sent_history(
    path: tauri::State<'_, DatabasePath>,
) -> Result<Vec<SentEntry>, String> {
    Store::open(&path.0)
        .and_then(|store| store.sent_history())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) async fn gmail_send_followup(
    app: AppHandle,
    initial_id: i64,
    body: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = app.state::<AccountOperation>();
        let _lock = guard
            .0
            .try_lock()
            .map_err(|_| "Another Gmail operation is in progress.".to_string())?;
        if body.trim().is_empty() || body.contains('\0') || body.len() > 65536 {
            return Err("Enter a follow-up message under 64 KiB.".into());
        }
        let path = app.state::<DatabasePath>();
        let mut store = Store::open(&path.0).map_err(|error| error.to_string())?;
        let initial = store
            .sent_history()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|entry| entry.id == initial_id)
            .ok_or("Sent email not found.")?;
        let (Some(subject), Some(parent), Some(thread)) = (
            initial.subject,
            initial.message_id,
            initial.thread_id.filter(|id| !id.is_empty()),
        ) else {
            return Err("Open this older message in Gmail to reply in its thread.".into());
        };
        let client = oauth::DesktopClient::read(&config_path(&app)?)?;
        let account = credentials::read(&app.config().identifier)?
            .ok_or("Connect Gmail before following up.")?;
        if !account.email.eq_ignore_ascii_case(&initial.sender) {
            return Err("Connect the Gmail account that sent the original message.".into());
        }
        let reply_subject = if subject.to_ascii_lowercase().starts_with("re:") {
            subject
        } else {
            format!("Re: {subject}")
        };
        let raw = batch_mail::encode(
            &account.email,
            &initial.recipient,
            &reply_subject,
            body.clone(),
            None,
            Some(&parent),
        )?;
        let (session, access) = client.verified_session(&account)?;
        store
            .send_followup(initial_id, &body, || {
                batch_mail::deliver(&session, &access, &raw, Some(&thread))
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "The follow-up was interrupted. Check Gmail Sent.".to_string())?
}
