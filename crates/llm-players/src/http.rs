use std::net::IpAddr;
use std::time::Duration;

use benchss_arena::{PlayerError, Turn};
use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
use reqwest::{Client, Response, StatusCode, Url};
use serde_json::Value;
use tokio::time::{sleep, timeout};

use crate::{Failed, LlmError, Protocol};

const RETRIES: u32 = 4;
const MAX_WAIT: Duration = Duration::from_secs(60);
/// Long enough for a reply of `MAX_TOKENS`, which arrives all at once.
const REQUEST_TIME: Duration = Duration::from_secs(1800);
const ERROR_CHARS: usize = 300;
const MAX_REPLY: usize = 16 * 1024 * 1024;
/// How long before the turn runs out a retry gives up, so that the server's failure arrives first.
const DEADLINE_MARGIN: Duration = Duration::from_millis(100);
/// How servers word a 400 for a conversation longer than the model can read.
const CONTEXT_FULL: [&str; 8] = [
    "prompt is too long",
    "context length",
    "context_length",
    "context limit",
    "context size",
    "context window",
    "maximum model length",
    "number of tokens allowed",
];

/// The one endpoint a player posts to, with its key and retries.
pub(crate) struct Http {
    client: Client,
    url: Url,
    key: Option<String>,
}

struct Failure {
    error: Failed,
    /// Whether another attempt may work.
    transient: bool,
    /// How long the server asks to wait before it.
    wait: Option<Duration>,
}

impl Http {
    pub(crate) fn new(
        protocol: Protocol,
        base_url: &str,
        key: Option<String>,
    ) -> Result<Http, LlmError> {
        let (path, header, prefix) = match protocol {
            Protocol::Anthropic => ("v1/messages", "x-api-key", ""),
            Protocol::OpenAi | Protocol::Text => ("chat/completions", "authorization", "Bearer "),
        };
        let url = Url::parse(&format!("{}/{path}", base_url.trim().trim_end_matches('/')))
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .ok_or_else(|| LlmError::InvalidUrl(base_url.to_owned()))?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(LlmError::Credentials);
        }
        let key = key.filter(|key| !key.is_empty());
        if key.is_some() && url.scheme() == "http" && !is_loopback(&url) {
            return Err(LlmError::ExposedKey);
        }
        let mut headers = HeaderMap::new();
        if let Some(key) = &key {
            let mut value = HeaderValue::from_str(&format!("{prefix}{key}"))
                .map_err(|_| LlmError::InvalidKey)?;
            value.set_sensitive(true);
            headers.insert(header, value);
        }
        if protocol == Protocol::Anthropic {
            headers.insert("anthropic-version", HeaderValue::from_static("2026-10-21"));
        }
        let client = Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIME)
            .build()
            .map_err(|error| LlmError::Client(error.to_string()))?;
        Ok(Http { client, url, key })
    }

    /// Posts until the server replies, with `RETRIES` more attempts if it fails. Only the attempt
    /// that works spends the turn. If the turn ends during a retry, the result is the server's
    /// last failure, so that it is not taken for a slow model.
    pub(crate) async fn post(&self, body: &Value, turn: &mut Turn<'_>) -> Result<Value, Failed> {
        let mut spent = turn.spent();
        let mut reply = self.attempt(body).await;
        for retry in 0..RETRIES {
            let failure = match reply {
                Err(failure) if failure.transient => failure,
                done => return done.map_err(|failure| failure.error),
            };
            let wait = failure.wait.unwrap_or(Duration::from_secs(1 << retry));
            turn.retrying(failure.error.message(), wait);
            turn.give_back(turn.spent().saturating_sub(spent) + wait);
            sleep(wait).await;
            spent = turn.spent();
            let left = match turn.limits().turn_time {
                Some(time) => time.saturating_sub(spent + DEADLINE_MARGIN),
                None => Duration::MAX,
            };
            reply = match timeout(left, self.attempt(body)).await {
                Ok(reply) => reply,
                Err(_) => return Err(failure.error),
            };
        }
        reply.map_err(|failure| failure.error)
    }

    async fn attempt(&self, body: &Value) -> Result<Value, Failure> {
        let transient = |text: String| Failure {
            error: self.error(&text),
            transient: true,
            wait: None,
        };
        let sent = self.client.post(self.url.clone()).json(body).send().await;
        let response =
            sent.map_err(|error| transient(format!("no reply from the server: {error}")))?;
        let status = response.status();
        let wait = retry_after(response.headers());
        let mut bytes = Vec::new();
        let read = read(response, &mut bytes).await;
        if status.is_success() {
            let whole =
                read.map_err(|error| transient(format!("the reply was cut off: {error}")))?;
            let json = if whole {
                serde_json::from_slice(&bytes).map_err(|error| format!("unreadable reply: {error}"))
            } else {
                Err(format!("the reply is over {} MB", MAX_REPLY / 1024 / 1024))
            };
            return json.map_err(|text| Failure {
                error: self.error(&text),
                transient: false,
                wait: None,
            });
        }
        let text = String::from_utf8_lossy(&bytes);
        let reason = status
            .canonical_reason()
            .map_or(String::new(), |reason| format!(" {reason}"));
        let error = format!("{}{reason}: {}", status.as_u16(), server_message(&text));
        Err(Failure {
            error: if is_context_full(status, &text) {
                Failed::ContextFull(self.printable(&error))
            } else {
                self.error(&error)
            },
            transient: is_transient(status),
            wait: wait.map(|seconds| Duration::from_secs(seconds).min(MAX_WAIT)),
        })
    }

    fn error(&self, text: &str) -> Failed {
        Failed::Turn(PlayerError::technical(self.printable(text)))
    }

    /// A server's words without the key, cut to a length the record can keep.
    pub(crate) fn printable(&self, text: &str) -> String {
        let text = match &self.key {
            Some(key) => text.replace(key.as_str(), "***"),
            None => text.to_owned(),
        };
        text.chars().take(ERROR_CHARS).collect()
    }
}

/// Reads the body into `bytes`; false if it is longer than `MAX_REPLY`.
async fn read(mut response: Response, bytes: &mut Vec<u8>) -> reqwest::Result<bool> {
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_REPLY {
            return Ok(false);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(true)
}

fn is_loopback(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(address) => address.to_canonical().is_loopback(),
        Err(_) => host == "localhost",
    }
}

fn is_context_full(status: StatusCode, body: &str) -> bool {
    let body = body.to_lowercase();
    status == StatusCode::BAD_REQUEST && CONTEXT_FULL.iter().any(|words| body.contains(words))
}

fn is_transient(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 409 | 429) || status.is_server_error()
}

fn retry_after(headers: &HeaderMap) -> Option<u64> {
    headers.get(RETRY_AFTER)?.to_str().ok()?.parse().ok()
}

fn server_message(body: &str) -> String {
    let json: Value = serde_json::from_str(body).unwrap_or_default();
    [&json["error"]["message"], &json["error"], &json["message"]]
        .into_iter()
        .find_map(Value::as_str)
        .unwrap_or(body)
        .to_owned()
}
