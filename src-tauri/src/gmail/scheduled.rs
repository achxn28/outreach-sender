use std::path::Path;

use chrono::Utc;
use tauri::{AppHandle, Manager};

use super::{batch_mail, config_path, credentials, oauth, AccountOperation};
use crate::storage::{live, schedule::ScheduledEntry, StorageResult, Store};

#[tauri::command]
pub(crate) async fn schedule_approved(
    app: AppHandle,
    expected_email: String,
    revision: i64,
    due_at: i64,
) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = app.state::<AccountOperation>();
        let _lock = guard
            .0
            .try_lock()
            .map_err(|_| "Another Gmail operation is in progress.")?;
        if crate::send_window::next_send_time() != Some(due_at) {
            return Err("The scheduled time changed. Review the send time again.".into());
        }
        let client = oauth::DesktopClient::read(&config_path(&app)?)?;
        let account = credentials::read(&app.config().identifier)?
            .filter(|saved| client.matches(saved) && saved.email == expected_email)
            .ok_or("The Gmail account changed. Review the sender again.")?;
        let path = app.state::<crate::DatabasePath>();
        let sender = account.email.to_ascii_lowercase();
        Store::open(&path.0)
            .and_then(|mut store| {
                store.schedule_approved(revision, &sender, due_at, |draft| {
                    // Validate the approved snapshot using the same encoder as immediate sends.
                    batch_mail::message(
                        &sender,
                        draft,
                        "<validation@outreach-sender.local>".into(),
                    )?;
                    Ok(())
                })
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "Scheduling was interrupted. Check Scheduled sends.".to_string())?
}

#[tauri::command]
pub(crate) fn scheduled_entries(
    path: tauri::State<'_, crate::DatabasePath>,
) -> Result<Vec<ScheduledEntry>, String> {
    Store::open(&path.0)
        .and_then(|store| store.scheduled_entries())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) fn cancel_scheduled(
    id: i64,
    path: tauri::State<'_, crate::DatabasePath>,
) -> Result<(), String> {
    Store::open(&path.0)
        .and_then(|mut store| store.cancel_scheduled(id))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) fn dismiss_schedule_error(
    id: i64,
    path: tauri::State<'_, crate::DatabasePath>,
) -> Result<(), String> {
    Store::open(&path.0)
        .and_then(|store| store.dismiss_schedule_error(id))
        .map_err(|error| error.to_string())
}

pub(crate) fn run_worker(identifier: &str, database: &Path) -> StorageResult<()> {
    let mut store = Store::open(database)?;
    loop {
        let now = Utc::now();
        if let Some(until) = crate::send_window::next_opening(now) {
            return store.defer_overdue(now.timestamp(), until);
        }
        let Some(entry) = store.next_due(now.timestamp())? else {
            return Ok(());
        };
        let prepare = || -> Result<_, String> {
            let config = database.with_file_name("gmail-oauth-client.json");
            let client = oauth::DesktopClient::read(&config)?;
            let account = credentials::read(identifier)?
                .filter(|saved| saved.email.eq_ignore_ascii_case(&entry.sender))
                .ok_or("Reconnect the Gmail account that approved this email.")?;
            let (session, access) = client.verified_session(&account)?;
            let lead = entry.draft.lead_id.as_deref().ok_or("Missing lead ID.")?;
            let id = live::wire_id(&entry.sender, &entry.batch, lead);
            let raw = batch_mail::message(&entry.sender, &entry.draft, id)?;
            Ok((session, access, raw))
        };
        let (session, access, raw) = match prepare() {
            Ok(prepared) => prepared,
            Err(error) => {
                store.scheduled_error(entry.id, &error)?;
                return Ok(()); // No Gmail delivery was attempted. Retry on the next poll.
            }
        };
        let now = Utc::now();
        if let Some(until) = crate::send_window::next_opening(now) {
            return store.defer_overdue(now.timestamp(), until);
        }
        if !store.deliver_scheduled(&entry, now.timestamp(), || {
            batch_mail::deliver(&session, &access, &raw, None)
        })? {
            return Ok(());
        }
    }
}
