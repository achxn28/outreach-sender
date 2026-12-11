use std::ffi::OsString;
use std::path::PathBuf;

use serde_json::json;

use crate::storage::{Batch, StorageResult, Store};

const HELP: &str = "outreach-sender import --file batch.json\noutreach-sender status\noutreach-sender reopen --batch batch-id\noutreach-sender receipt --batch batch-id\noutreach-sender check --file batch.json --opportunities opportunities.csv --activities activities.csv";

pub(crate) fn database_path(identifier: &str) -> StorageResult<PathBuf> {
    let directory = dirs::data_local_dir()
        .ok_or("Cannot locate the app data directory.")?
        .join(identifier);
    std::fs::create_dir_all(&directory)?;
    Ok(directory.join("outreach.sqlite3"))
}

pub(crate) fn run(args: &[OsString], identifier: &str) -> StorageResult<()> {
    match args {
        [flag] if flag == "--help" || flag == "-h" => println!("{HELP}"),
        [command, flag, file] if command == "import" && flag == "--file" => {
            let batch = crate::import::read(&PathBuf::from(file))?;
            let id = batch.batch_id.as_deref().unwrap_or_default();
            let mut store = Store::open(&database_path(identifier)?)?;
            if store.import(&batch)? {
                println!("Imported {id} with {} drafts.", batch.drafts.len());
            } else {
                println!("Batch {id} was already imported. Saved drafts are unchanged.");
            }
        }
        [command] if command == "schedule-worker" => {
            crate::gmail::scheduled::run_worker(identifier, &database_path(identifier)?)?;
        }
        [command] if command == "status" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&status(&database_path(identifier)?)?)?
            );
        }
        [command, file_flag, file, opp_flag, opportunities, activity_flag, activities]
            if command == "check"
                && file_flag == "--file"
                && opp_flag == "--opportunities"
                && activity_flag == "--activities" =>
        {
            let batch = crate::import::read(&PathBuf::from(file))?;
            let leads = crate::tracker::check(
                &batch,
                &PathBuf::from(opportunities),
                &PathBuf::from(activities),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema_version": 1, "batch_id": batch.batch_id, "leads": leads
                }))?
            );
        }
        [command, flag, id] if command == "receipt" && flag == "--batch" => {
            let id = id.to_str().ok_or("Batch ID must be UTF-8.")?;
            let (active, archived) = Store::open(&database_path(identifier)?)?.batches()?;
            let batch = active
                .iter()
                .map(|saved| &saved.batch)
                .chain(archived.iter())
                .find(|batch| batch.batch_id.as_deref() == Some(id))
                .ok_or("No batch with that ID.")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&crate::receipt::rehearsal(batch)?)?
            );
        }
        [command, flag, id] if command == "reopen" && flag == "--batch" => {
            let id = id.to_str().ok_or("Batch ID must be UTF-8.")?;
            let mut store = Store::open(&database_path(identifier)?)?;
            if store.reopen(id)? {
                println!("Reopened {id}.");
            } else {
                println!("Batch {id} is already active.");
            }
        }
        _ => return Err(format!("Usage:\n{HELP}").into()),
    }
    Ok(())
}

pub(crate) fn status(path: &std::path::Path) -> StorageResult<serde_json::Value> {
    let mut store = Store::open(path)?;
    let blocked = store.blocked_recipients()?;
    let (active, archived) = store.batches()?;
    Ok(json!({
        "schema_version": 1,
        "active": active.map(|saved| overview(&saved.batch)),
        "archived": archived.iter().map(overview).collect::<Vec<_>>(),
        "blocked": blocked,
    }))
}

fn overview(batch: &Batch) -> serde_json::Value {
    json!({
        "batch_id": batch.batch_id,
        "campaign_id": batch.campaign_id,
        "receipt": batch.receipt,
        "drafts": batch.drafts.iter().map(|draft| json!({
            "lead_id": draft.lead_id,
            "to": draft.to,
            "state": draft.state,
            "attempts": draft.attempts
        })).collect::<Vec<_>>()
    })
}
