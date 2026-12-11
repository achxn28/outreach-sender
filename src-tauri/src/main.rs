#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::webview::NewWindowResponse;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

mod cli;
mod gmail;
mod import;
mod prepare;
mod receipt;
mod send_window;
mod storage;
mod tracker;
mod worker_service;

struct DatabasePath(std::path::PathBuf);

#[tauri::command]
fn load_batch(path: tauri::State<'_, DatabasePath>) -> Result<Option<storage::SavedBatch>, String> {
    storage::Store::open(&path.0)
        .and_then(|store| store.load())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn save_batch(
    path: tauri::State<'_, DatabasePath>,
    revision: i64,
    batch: storage::Batch,
) -> Result<i64, String> {
    storage::Store::open(&path.0)
        .and_then(|store| store.save(revision, &batch))
        .map_err(|error| error.to_string())
}

fn open_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    let handle = app.clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Outreach Sender")
        .inner_size(1280., 820.)
        .min_inner_size(460., 520.)
        .background_color(tauri::webview::Color(24, 24, 23, 255))
        .on_navigation(|url| url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        .on_new_window(move |url, _| {
            if import::valid_source(url.as_str()) {
                let _ = handle.opener().open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

fn main() {
    let context = tauri::generate_context!();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        if let Err(error) = cli::run(&args, &context.config().identifier) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(gmail::AccountOperation::default())
        .invoke_handler(tauri::generate_handler![
            load_batch,
            save_batch,
            prepare::prepare_batch,
            send_window::next_send_time,
            worker_service::background_status,
            worker_service::set_background_sends,
            gmail::scheduled::schedule_approved,
            gmail::scheduled::scheduled_entries,
            gmail::scheduled::cancel_scheduled,
            gmail::scheduled::dismiss_schedule_error,
            gmail::gmail_status,
            gmail::gmail_connect,
            gmail::gmail_verify,
            gmail::gmail_test_send,
            gmail::batch_mail::gmail_send_approved,
            gmail::followup::gmail_sent_history,
            gmail::followup::gmail_send_followup,
            gmail::gmail_forget
        ])
        .setup(|app| {
            let directory = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&directory)?;
            app.manage(DatabasePath(directory.join("outreach.sqlite3")));
            open_window(app.handle())?;
            Ok(())
        })
        .build(context)
        .expect("failed to initialize Outreach Sender")
        .run(|app, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } if app.get_webview_window("main").is_none() => {
                if let Err(error) = open_window(app) {
                    eprintln!("failed to reopen Outreach Sender: {error}");
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            _ => {}
        });
}
