#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::webview::NewWindowResponse;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

fn open_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    let handle = app.clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Outreach Sender")
        .inner_size(1280., 820.)
        .min_inner_size(460., 520.)
        .background_color(tauri::webview::Color(24, 24, 23, 255))
        .on_navigation(|url| url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        .on_new_window(move |url, _| {
            if url.as_str() == "https://example.org/" {
                let _ = handle.opener().open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            open_window(app.handle())?;
            Ok(())
        })
        .build(tauri::generate_context!())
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
