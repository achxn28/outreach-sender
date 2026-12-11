pub(crate) mod batch_mail;
mod callback;
mod credentials;
pub(crate) mod followup;
mod oauth;
pub(crate) mod scheduled;
mod test_mail;

use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[derive(Default)]
pub(crate) struct AccountOperation(Mutex<()>);

#[derive(serde::Serialize)]
pub(crate) struct AccountStatus {
    config_path: PathBuf,
    configured: bool,
    email: Option<String>,
    test_message_id: Option<String>,
}

fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|directory| directory.join("gmail-oauth-client.json"))
        .map_err(|_| "Could not locate the Gmail OAuth client file.".into())
}

fn status(app: &AppHandle) -> Result<AccountStatus, String> {
    let config_path = config_path(app)?;
    let configured = config_path.is_file();
    let email = if configured {
        let client = oauth::DesktopClient::read(&config_path)?;
        credentials::read(&app.config().identifier)?
            .filter(|saved| client.matches(saved))
            .map(|saved| saved.email)
    } else {
        None
    };
    Ok(AccountStatus {
        config_path,
        configured,
        email,
        test_message_id: None,
    })
}

fn connect(app: &AppHandle) -> Result<AccountStatus, String> {
    let client = oauth::DesktopClient::read(&config_path(app)?)?;
    let state = oauth::random_token()?;
    let verifier = oauth::random_token()?;
    let callback = callback::Callback::open()?;
    let redirect = callback.redirect.clone();
    let url = client.authorize(&redirect, &state, &verifier)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| "Could not open Google sign-in in your browser.".to_string())?;
    let code = callback.receive(&state)?;
    let account = client.exchange(&code, &verifier, &redirect)?;
    credentials::save(&app.config().identifier, &account)?;
    status(app)
}

fn verify(app: &AppHandle) -> Result<AccountStatus, String> {
    let client = oauth::DesktopClient::read(&config_path(app)?)?;
    let account = credentials::read(&app.config().identifier)?
        .ok_or("Connect Gmail before checking the account.")?;
    client.verified_session(&account)?;
    status(app)
}

enum Operation {
    Status,
    Connect,
    Verify,
    Forget,
    TestSend(String),
}

async fn run(app: AppHandle, operation: Operation) -> Result<AccountStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = app.state::<AccountOperation>();
        let _lock = guard
            .0
            .try_lock()
            .map_err(|_| "Another Gmail account operation is already in progress.".to_string())?;
        match operation {
            Operation::Status => status(&app),
            Operation::Connect => connect(&app),
            Operation::Verify => verify(&app),
            Operation::TestSend(expected_email) => {
                let config_path = config_path(&app)?;
                let client = oauth::DesktopClient::read(&config_path)?;
                let account = credentials::read(&app.config().identifier)?
                    .ok_or("Connect Gmail before sending a test email.")?;
                if account.email != expected_email {
                    return Err("The saved Gmail account changed. Reopen account settings.".into());
                }
                let (session, access) = client.verified_session(&account)?;
                let message_id = test_mail::send(&session, &access, &account.email)?;
                Ok(AccountStatus {
                    config_path,
                    configured: true,
                    email: Some(account.email),
                    test_message_id: Some(message_id),
                })
            }
            Operation::Forget => {
                credentials::forget(&app.config().identifier)?;
                status(&app)
            }
        }
    })
    .await
    .map_err(|_| "The Gmail account operation stopped.".to_string())?
}

#[tauri::command]
pub(crate) async fn gmail_status(app: AppHandle) -> Result<AccountStatus, String> {
    run(app, Operation::Status).await
}

#[tauri::command]
pub(crate) async fn gmail_connect(app: AppHandle) -> Result<AccountStatus, String> {
    run(app, Operation::Connect).await
}

#[tauri::command]
pub(crate) async fn gmail_verify(app: AppHandle) -> Result<AccountStatus, String> {
    run(app, Operation::Verify).await
}

#[tauri::command]
pub(crate) async fn gmail_forget(app: AppHandle) -> Result<AccountStatus, String> {
    run(app, Operation::Forget).await
}

#[tauri::command]
pub(crate) async fn gmail_test_send(
    app: AppHandle,
    expected_email: String,
) -> Result<AccountStatus, String> {
    run(app, Operation::TestSend(expected_email)).await
}
