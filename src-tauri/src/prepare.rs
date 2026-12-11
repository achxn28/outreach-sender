use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[tauri::command]
pub(crate) async fn prepare_batch(
    path: tauri::State<'_, crate::DatabasePath>,
    limit: u8,
    background: String,
) -> Result<serde_json::Value, String> {
    if !(1..=10).contains(&limit) || background.len() > 8_000 {
        return Err("Use 1–10 leads and at most 8,000 bytes of sender facts.".into());
    }
    let database = path.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("Could not locate the Outreach Sender checkout.")?;
        let script = root.join("scripts/import-tracker.mjs");
        if !script.is_file() {
            return Err("The Outreach Sender checkout has moved. Rebuild the app from its current location.".into());
        }
        let status = crate::cli::status(&database).map_err(|error| error.to_string())?;
        let request = serde_json::to_vec(&serde_json::json!({
            "status": status,
            "background": background,
        }))
        .map_err(|error| error.to_string())?;

        // A Finder-launched app does not inherit a Homebrew shell's PATH.
        let mut paths: Vec<_> = std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .collect();
        paths.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into(), "/usr/bin".into()]);
        let mut child = Command::new("node")
            .env("PATH", std::env::join_paths(paths).map_err(|error| error.to_string())?)
            .args(["--conditions=react-server"])
            .arg(script)
            .args(["--prepare", "--limit", &limit.to_string()])
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Could not start Node 24: {error}"))?;
        let input = child.stdin.take().ok_or("Could not open the batch preparation command.")?;
        let written = (&input).write_all(&request);
        drop(input);
        let output = child.wait_with_output().map_err(|error| error.to_string())?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(error.lines().last().unwrap_or("Batch preparation failed.").into());
        }
        written.map_err(|error| error.to_string())?;
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "Batch preparation was interrupted.".to_string())?
}
