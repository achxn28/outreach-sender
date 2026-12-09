use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::blocking::Client;
use serde::Deserialize;

pub(super) const SEND_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages/send";

#[derive(Deserialize)]
pub(super) struct Accepted {
    pub(super) id: String,
    #[serde(rename = "threadId")]
    pub(super) thread_id: Option<String>,
}

fn message(email: &str) -> Result<String, String> {
    if !email.is_ascii()
        || email.bytes().filter(|byte| *byte == b'@').count() != 1
        || email.starts_with('@')
        || email.ends_with('@')
        || !email
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-@".contains(&byte))
    {
        return Err("The verified address cannot be used for the Gmail test message.".into());
    }
    let raw = format!(
        "From: {email}\r\nTo: {email}\r\nSubject: Outreach Sender connection test\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n\
         This is the test message you requested from Outreach Sender.\r\n"
    );
    Ok(URL_SAFE_NO_PAD.encode(raw))
}

pub(super) fn send(client: &Client, access: &str, email: &str) -> Result<String, String> {
    let raw = message(email)?;
    let unknown = "Gmail's result is uncertain. Check Gmail Sent before trying again.";
    let response = client
        .post(SEND_URL)
        .bearer_auth(access)
        .json(&serde_json::json!({ "raw": raw }))
        .send()
        .map_err(|_| unknown.to_string())?;
    if response.status().is_server_error() || response.status().as_u16() == 408 {
        return Err(unknown.into());
    }
    if !response.status().is_success() {
        return Err(format!(
            "Gmail did not accept the test email (HTTP {}).",
            response.status().as_u16()
        ));
    }
    let accepted: Accepted = response.json().map_err(|_| unknown.to_string())?;
    if accepted.id.is_empty() {
        return Err(unknown.into());
    }
    Ok(accepted.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_is_only_addressed_to_the_verified_account() {
        let email = "sender+test@gmail.com";
        let raw = URL_SAFE_NO_PAD.decode(message(email).unwrap()).unwrap();
        let text = String::from_utf8(raw).unwrap();
        assert!(text.starts_with(&format!("From: {email}\r\nTo: {email}\r\n")));
        assert!(text.contains("\r\n\r\nThis is the test message"));
        assert!(!text.contains("\r\nBcc:"));
        assert!(message("sender@gmail.com\r\nBcc: other@example.org").is_err());
        assert!(message("sender@gmail.com,other@example.org").is_err());
    }
}
