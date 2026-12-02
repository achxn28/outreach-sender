use std::{io::Read, path::Path, time::Duration};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{blocking::Client, redirect::Policy};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::Deserialize;
use tauri::Url;

use super::credentials::Credentials;

const AUTHORIZE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const USERINFO: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const SEND_SCOPE: &str = "https://www.googleapis.com/auth/gmail.send";

#[derive(Deserialize)]
struct ClientFile {
    installed: DesktopClient,
}

#[derive(Deserialize)]
pub(super) struct DesktopClient {
    client_id: String,
    client_secret: String,
}

impl DesktopClient {
    pub(super) fn read(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|_| {
                "Place your Google Desktop app client JSON at the location shown.".to_string()
            })?
            .take(32769)
            .read_to_end(&mut bytes)
            .map_err(|_| "The Google OAuth client file could not be read.".to_string())?;
        if bytes.len() > 32768 {
            return Err("The Google OAuth client file is too large.".into());
        }
        let parsed: ClientFile = serde_json::from_slice(&bytes).map_err(|_| {
            "Use the downloaded JSON for a Google OAuth Desktop app client.".to_string()
        })?;
        let client = parsed.installed;
        if !client.client_id.ends_with(".apps.googleusercontent.com")
            || client.client_id.chars().any(char::is_whitespace)
            || client.client_secret.trim().is_empty()
        {
            return Err("The desktop OAuth client ID or secret is invalid.".into());
        }
        Ok(client)
    }

    pub(super) fn matches(&self, credentials: &Credentials) -> bool {
        self.client_id == credentials.client_id
    }

    pub(super) fn authorize(
        &self,
        redirect: &Url,
        state: &str,
        verifier: &str,
    ) -> Result<Url, String> {
        let mut url = Url::parse(AUTHORIZE).map_err(|error| error.to_string())?;
        let scopes = format!("openid email {SEND_SCOPE}");
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("response_type", "code"),
            ("scope", &scopes),
            ("state", state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent select_account"),
        ]);
        Ok(url)
    }

    pub(super) fn exchange(
        &self,
        code: &str,
        verifier: &str,
        redirect: &Url,
    ) -> Result<Credentials, String> {
        let client = http_client()?;
        let tokens = token(
            &client,
            &[
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("code", code),
                ("code_verifier", verifier),
                ("redirect_uri", redirect.as_str()),
                ("grant_type", "authorization_code"),
            ],
        )?;
        tokens.require_send_scope(true)?;
        let user = identity(&client, &tokens.access_token)?;
        let refresh_token = tokens
            .refresh_token
            .filter(|value| !value.is_empty())
            .ok_or("Google did not issue a refresh token. Reconnect and allow consent.")?;
        Ok(Credentials {
            client_id: self.client_id.clone(),
            email: user.email,
            refresh_token,
        })
    }

    pub(super) fn verified_session(
        &self,
        credentials: &Credentials,
    ) -> Result<(Client, String), String> {
        if !self.matches(credentials) {
            return Err(
                "The saved account uses a different Google OAuth client. Connect again.".into(),
            );
        }
        let client = http_client()?;
        let tokens = token(
            &client,
            &[
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("refresh_token", credentials.refresh_token.as_str()),
                ("grant_type", "refresh_token"),
            ],
        )?;
        tokens.require_send_scope(false)?;
        let user = identity(&client, &tokens.access_token)?;
        if !user.email.eq_ignore_ascii_case(&credentials.email) {
            return Err(
                "The Google account no longer matches the saved address. Connect again.".into(),
            );
        }
        Ok((client, tokens.access_token))
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    scope: Option<String>,
}

impl TokenResponse {
    fn require_send_scope(&self, initial: bool) -> Result<(), String> {
        if self.scope.as_deref().map_or(!initial, |scopes| {
            scopes.split_whitespace().any(|scope| scope == SEND_SCOPE)
        }) {
            Ok(())
        } else {
            Err("Google did not grant Gmail send permission. Reconnect and allow it.".into())
        }
    }
}

#[derive(Deserialize)]
struct Identity {
    email: String,
    email_verified: bool,
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| "Could not initialize the Google connection.".into())
}

fn token(client: &Client, form: &[(&str, &str)]) -> Result<TokenResponse, String> {
    let response = client
        .post(TOKEN)
        .form(form)
        .send()
        .map_err(|_| "Could not reach Google's token service.".to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Google rejected OAuth (HTTP {}). Check the client file or reconnect.",
            response.status().as_u16()
        ));
    }
    let tokens: TokenResponse = response
        .json()
        .map_err(|_| "Google returned an incomplete token response.".to_string())?;
    if tokens.access_token.is_empty() {
        return Err("Google did not return an access token.".into());
    }
    Ok(tokens)
}

fn identity(client: &Client, access_token: &str) -> Result<Identity, String> {
    let user: Identity = client
        .get(USERINFO)
        .bearer_auth(access_token)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(reqwest::blocking::Response::json)
        .map_err(|_| "Google did not return the signed-in email address.".to_string())?;
    if !user.email_verified || user.email.trim().is_empty() {
        return Err("Google did not verify the signed-in email address.".into());
    }
    Ok(user)
}

pub(super) fn random_token() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Could not generate secure OAuth randomness.".to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorizes_with_pkce_and_narrow_scopes() {
        let oauth = DesktopClient {
            client_id: "test.apps.googleusercontent.com".into(),
            client_secret: "test-secret".into(),
        };
        let redirect = Url::parse("http://127.0.0.1:3000/oauth/callback").unwrap();
        let url = oauth
            .authorize(
                &redirect,
                "expected-state",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            )
            .unwrap();
        let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(
            query["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(query["scope"], format!("openid email {SEND_SCOPE}"));
        assert_eq!(query["state"], "expected-state");
        assert_eq!(query["redirect_uri"], redirect.as_str());
        assert!(!url.as_str().contains("test-secret"));
        assert_ne!(random_token().unwrap(), random_token().unwrap());
    }

    #[test]
    fn accepts_only_desktop_clients_and_granted_send_scope() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gmail-oauth-client.json");
        let config = serde_json::json!({
            "installed": {"client_id": "test.apps.googleusercontent.com", "client_secret": "test-secret"}
        });
        std::fs::write(&path, config.to_string()).unwrap();
        assert!(DesktopClient::read(&path).is_ok());
        std::fs::write(
            &path,
            serde_json::json!({"web": config["installed"]}).to_string(),
        )
        .unwrap();
        assert!(DesktopClient::read(&path).is_err());

        let mut response = TokenResponse {
            access_token: "test-token".into(),
            refresh_token: None,
            scope: None,
        };
        assert!(response.require_send_scope(true).is_err());
        assert!(response.require_send_scope(false).is_ok());
        response.scope = Some("openid email".into());
        assert!(response.require_send_scope(false).is_err());
        response.scope = Some(format!("openid email {SEND_SCOPE}"));
        assert!(response.require_send_scope(true).is_ok());
    }
}
