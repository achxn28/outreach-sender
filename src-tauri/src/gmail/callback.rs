use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use tauri::Url;

const CALLBACK_PATH: &str = "/oauth/callback";

pub(super) struct Callback {
    listener: TcpListener,
    pub(super) redirect: Url,
}

impl Callback {
    pub(super) fn open() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let redirect = Url::parse(&format!("http://127.0.0.1:{port}{CALLBACK_PATH}"))
            .map_err(|error| error.to_string())?;
        Ok(Self { listener, redirect })
    }

    pub(super) fn receive(self, state: &str) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline {
            let (mut stream, _) = match self.listener.accept() {
                Ok(pair) => pair,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(60));
                    continue;
                }
                Err(error) => return Err(error.to_string()),
            };
            let timeout = Some(Duration::from_secs(2));
            if stream.set_read_timeout(timeout).is_err()
                || stream.set_write_timeout(timeout).is_err()
            {
                continue;
            }
            let mut line = String::new();
            let mut reader = BufReader::new(&mut stream).take(8192);
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let result = parse(&line, state, &self.redirect);
            let (status, body) = if result.is_some() {
                (
                    "200 OK",
                    "Return to Outreach Sender to check the connection.",
                )
            } else {
                (
                    "400 Bad Request",
                    "This request does not match an Outreach Sender sign-in.",
                )
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            if let Some(result) = result {
                return result;
            }
        }
        Err("Google sign-in timed out. Try connecting again.".into())
    }
}

fn parse(line: &str, expected_state: &str, redirect: &Url) -> Option<Result<String, String>> {
    if !line.ends_with('\n') {
        return None;
    }
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    if !target.starts_with("/oauth/callback?") {
        return None;
    }
    let url = redirect.join(target).ok()?;
    let mut state = None;
    let mut code = None;
    let mut denied = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "state" => {
                if state.replace(value).is_some() {
                    return None;
                }
            }
            "code" => {
                if code.replace(value).is_some() {
                    return None;
                }
            }
            "error" => denied = true,
            _ => {}
        }
    }
    if state.as_deref() != Some(expected_state) {
        return None;
    }
    Some(if denied {
        Err("Google sign-in was declined.".into())
    } else {
        code.filter(|value| !value.is_empty())
            .map(|value| value.into_owned())
            .ok_or_else(|| "Google did not return an authorization code.".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_expected_callback() {
        let redirect = Url::parse("http://127.0.0.1:3000/oauth/callback").unwrap();
        let check = |line| parse(line, "actual-state", &redirect);
        assert!(check("GET /oauth/callback?state=wrong&code=abc HTTP/1.1\r\n").is_none());
        assert!(check("GET /?state=actual-state&code=abc HTTP/1.1\r\n").is_none());
        assert!(
            check("GET /oauth/callback?state=actual-state&code=one&code=two HTTP/1.1\r\n")
                .is_none()
        );
        assert_eq!(
            check("GET /oauth/callback?state=actual-state&code=a%2Bb HTTP/1.1\r\n").unwrap(),
            Ok("a+b".into())
        );
        assert!(
            check("GET /oauth/callback?state=actual-state&error=access_denied HTTP/1.1\r\n")
                .unwrap()
                .is_err()
        );
    }
}
