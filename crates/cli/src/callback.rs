//! The loopback address the browser returns to after sign-in: `http://127.0.0.1:<port>/callback`.

use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{Sender, channel};
use tokio::time::timeout;
use url::Url;

/// The loopback ports the sign-in client allows, tried in order.
pub const PORTS: [u16; 3] = [8250, 8251, 8252];

/// How long the browser has to come back.
const PATIENCE: Duration = Duration::from_secs(300);

/// How long one connection has to send its request line.
const HASTE: Duration = Duration::from_secs(5);

/// The longest request line read, in bytes.
const LIMIT: usize = 8192;

/// What the browser brought back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The sign-in finished with a code.
    Code { code: String, state: String },
    /// The sign-in server refused, with its reason and the state it answers.
    Refused {
        error: String,
        description: Option<String>,
        state: Option<String>,
    },
    /// A request for another page, such as the browser's icon.
    Elsewhere,
}

/// Listens on the first free loopback port.
pub async fn bind() -> anyhow::Result<(TcpListener, u16)> {
    for port in PORTS {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            return Ok((listener, port));
        }
    }
    bail!("ports 8250 to 8252 are all in use; close what uses them, or run `remix login --device`")
}

/// Waits for the browser's callback carrying `state` and answers it with a short page.
pub async fn wait(listener: &TcpListener, state: &str) -> anyhow::Result<String> {
    timeout(PATIENCE, receive(listener, state))
        .await
        .context("sign-in took longer than five minutes; run `remix login` again")?
}

/// Reads a callback's request line, `GET /callback?code=..&state=.. HTTP/1.1`.
pub fn parse(line: &str) -> Option<Reply> {
    let mut parts = line.split_whitespace();
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return None;
    };
    let url = Url::parse("http://127.0.0.1/").ok()?.join(target).ok()?;
    if url.path() != "/callback" {
        return Some(Reply::Elsewhere);
    }
    let field = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if let Some(error) = field("error") {
        return Some(Reply::Refused {
            error,
            description: field("error_description"),
            state: field("state"),
        });
    }
    Some(Reply::Code {
        code: field("code")?,
        state: field("state")?,
    })
}

/// How a sign-in ended: with its code, or with the sign-in server's reason for refusing.
type Verdict = Result<String, String>;

/// Answers connections, each in a task of its own, until one ends the sign-in for `state`.
/// A connection that sends nothing, or anything else, never holds up the real callback.
async fn receive(listener: &TcpListener, state: &str) -> anyhow::Result<String> {
    let (sender, mut verdicts) = channel::<Verdict>(1);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                tokio::spawn(serve(stream, state.to_string(), sender.clone()));
            }
            Some(verdict) = verdicts.recv() => {
                return verdict.map_err(|reason| anyhow!("sign-in did not finish: {reason}"));
            }
        }
    }
}

/// Answers one connection, and reports the verdict when it brings one for `state`.
async fn serve(mut stream: TcpStream, state: String, verdicts: Sender<Verdict>) {
    let Ok(Ok(line)) = timeout(HASTE, read_line(&mut stream)).await else {
        return;
    };
    let verdict = match parse(&line) {
        Some(Reply::Code { code, state: given }) if given == state => Ok(code),
        Some(Reply::Refused {
            error,
            description,
            state: Some(given),
        }) if given == state => Err(strip_controls(&description.unwrap_or(error))),
        Some(Reply::Code { .. } | Reply::Refused { .. }) => {
            let message = "This sign-in is not the one `remix login` started.";
            return answer(&mut stream, "400 Bad Request", message).await;
        }
        Some(Reply::Elsewhere) | None => {
            return answer(&mut stream, "404 Not Found", "Nothing here.").await;
        }
    };
    match &verdict {
        Ok(_) => answer(&mut stream, "200 OK", "Signed in. You can close this tab.").await,
        Err(_) => {
            let message = "Sign-in did not finish. See your terminal.";
            answer(&mut stream, "400 Bad Request", message).await;
        }
    }
    // The sign-in may have ended already; then nobody listens for this verdict.
    let _ = verdicts.send(verdict).await;
}

/// The text without control characters, so a reason from the browser cannot drive the terminal.
fn strip_controls(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

/// Reads the first line of a request.
async fn read_line(stream: &mut TcpStream) -> anyhow::Result<String> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buffer.windows(2).any(|pair| pair == b"\r\n") && buffer.len() < LIMIT {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let text = String::from_utf8_lossy(&buffer);
    Ok(text.lines().next().unwrap_or_default().to_string())
}

/// Sends a small HTML page and closes the connection.
async fn answer(stream: &mut TcpStream, status: &str, message: &str) {
    let body = render_page(message);
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The browser may already be gone; the terminal reports what matters.
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The page the browser shows.
fn render_page(message: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>RemixCloud</title></head>\
<body style=\"background:#0B1220;color:#F7FAFC;font-family:ui-monospace,monospace;display:flex;\
align-items:center;justify-content:center;height:100vh;margin:0\">\
<p><strong style=\"color:#06B6D4\">RemixCloud</strong><br>{message}</p></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_code_and_state() {
        assert_eq!(
            parse("GET /callback?state=abc&session_state=x&code=c0de%2Fz HTTP/1.1"),
            Some(Reply::Code {
                code: "c0de/z".into(),
                state: "abc".into()
            })
        );
    }

    #[test]
    fn reads_a_refusal() {
        assert_eq!(
            parse(
                "GET /callback?error=access_denied&error_description=User+said+no&state=abc HTTP/1.1"
            ),
            Some(Reply::Refused {
                error: "access_denied".into(),
                description: Some("User said no".into()),
                state: Some("abc".into()),
            })
        );
        assert_eq!(
            parse("GET /callback?error=access_denied HTTP/1.1"),
            Some(Reply::Refused {
                error: "access_denied".into(),
                description: None,
                state: None,
            })
        );
    }

    #[test]
    fn strips_control_characters_from_a_reason() {
        assert_eq!(
            strip_controls("no\u{1b}[31m way\r\n\u{7}\u{9b}"),
            "no[31m way"
        );
    }

    /// Sends one request line and reads the whole answer.
    async fn request(address: std::net::SocketAddr, target: &str) -> String {
        let mut stream = TcpStream::connect(address).await.unwrap();
        let line = format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n");
        stream.write_all(line.as_bytes()).await.unwrap();
        let mut page = String::new();
        stream.read_to_string(&mut page).await.unwrap();
        page
    }

    #[tokio::test]
    async fn an_idle_connection_does_not_hold_up_the_callback() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = tokio::spawn(async move {
            let idle = TcpStream::connect(address).await.unwrap();
            let mut partial = TcpStream::connect(address).await.unwrap();
            partial.write_all(b"GET /callback?code=").await.unwrap();
            let page = request(address, "/callback?code=k&state=s1").await;
            drop((idle, partial));
            page
        });
        let code = timeout(Duration::from_secs(2), wait(&listener, "s1")).await;
        assert_eq!(code.unwrap().unwrap(), "k");
        assert!(browser.await.unwrap().starts_with("HTTP/1.1 200 OK"));
    }

    #[tokio::test]
    async fn a_refusal_counts_only_with_the_state() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = tokio::spawn(async move {
            let stateless = request(address, "/callback?error=access_denied").await;
            let foreign = request(address, "/callback?error=access_denied&state=other").await;
            let own = request(
                address,
                "/callback?error=access_denied&error_description=said%1B%5B2J+no&state=s1",
            )
            .await;
            (stateless, foreign, own)
        });
        let error = wait(&listener, "s1").await.unwrap_err();
        assert_eq!(error.to_string(), "sign-in did not finish: said[2J no");
        let (stateless, foreign, own) = browser.await.unwrap();
        assert!(stateless.starts_with("HTTP/1.1 400 Bad Request"));
        assert!(stateless.contains("not the one"));
        assert!(foreign.starts_with("HTTP/1.1 400 Bad Request"));
        assert!(foreign.contains("not the one"));
        assert!(own.contains("See your terminal."));
    }

    #[tokio::test]
    async fn a_code_for_another_state_is_passed_over() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = tokio::spawn(async move {
            let foreign = request(address, "/callback?code=x&state=other").await;
            request(address, "/callback?code=k&state=s1").await;
            foreign
        });
        assert_eq!(wait(&listener, "s1").await.unwrap(), "k");
        assert!(
            browser
                .await
                .unwrap()
                .starts_with("HTTP/1.1 400 Bad Request")
        );
    }

    #[test]
    fn ignores_other_requests() {
        assert_eq!(parse("GET /favicon.ico HTTP/1.1"), Some(Reply::Elsewhere));
        assert_eq!(parse("GET /callback?code=x HTTP/1.1"), None);
        assert_eq!(parse("POST /callback?code=x&state=y HTTP/1.1"), None);
        assert_eq!(parse(""), None);
    }

    #[tokio::test]
    async fn answers_the_browser_and_returns_the_code() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = tokio::spawn(async move {
            let mut icon = TcpStream::connect(address).await.unwrap();
            icon.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut ignored = String::new();
            icon.read_to_string(&mut ignored).await.unwrap();
            let mut stream = TcpStream::connect(address).await.unwrap();
            stream
                .write_all(b"GET /callback?code=k&state=s1 HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut page = String::new();
            stream.read_to_string(&mut page).await.unwrap();
            page
        });
        assert_eq!(wait(&listener, "s1").await.unwrap(), "k");
        let page = browser.await.unwrap();
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("Signed in. You can close this tab."));
    }
}
