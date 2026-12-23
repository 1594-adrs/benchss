use std::time::Duration;

use benchss_arena::PlayerError;
use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
use reqwest::{Client, StatusCode, Url};
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

use crate::{LlmError, Protocol};

const RETRIES: u32 = 4;
const MAX_WAIT: Duration = Duration::from_secs(60);
const REQUEST_TIME: Duration = Duration::from_secs(600);
const ERROR_CHARS: usize = 300;

/// The one endpoint a player posts to, with its key and retries.
pub(crate) struct Http {
    client: Client,
    url: Url,
    key: Option<String>,
}

struct Failure {
    error: PlayerError,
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
        let key = key.filter(|key| !key.is_empty());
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

    /// Posts until the server replies, with `RETRIES` more attempts if it fails. A `deadline` that
    /// passes meanwhile returns the server's failure, so that it is not taken for a slow model.
    pub(crate) async fn post(
        &self,
        body: &Value,
        deadline: Option<Instant>,
    ) -> Result<Value, PlayerError> {
        let failure = match self.attempt(body).await {
            Err(failure) if failure.transient => failure,
            done => return done.map_err(|failure| failure.error),
        };
        let retries = self.retry(body, failure.wait);
        match deadline {
            Some(deadline) => timeout_at(deadline, retries)
                .await
                .unwrap_or(Err(failure.error)),
            None => retries.await,
        }
    }

    async fn retry(&self, body: &Value, mut wait: Option<Duration>) -> Result<Value, PlayerError> {
        let mut attempt = 0;
        loop {
            tokio::time::sleep(wait.unwrap_or(Duration::from_secs(1 << attempt))).await;
            attempt += 1;
            match self.attempt(body).await {
                Err(failure) if failure.transient && attempt < RETRIES => wait = failure.wait,
                done => return done.map_err(|failure| failure.error),
            }
        }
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
        if status.is_success() {
            let bytes = response.bytes().await;
            let bytes =
                bytes.map_err(|error| transient(format!("the reply was cut off: {error}")))?;
            return serde_json::from_slice(&bytes).map_err(|error| Failure {
                error: self.error(&format!("unreadable reply: {error}")),
                transient: false,
                wait: None,
            });
        }
        let wait = retry_after(response.headers());
        let text = response.text().await.unwrap_or_default();
        Err(Failure {
            error: self.error(&format!("{status}: {}", server_message(&text))),
            transient: is_transient(status),
            wait: wait.map(|seconds| Duration::from_secs(seconds).min(MAX_WAIT)),
        })
    }

    fn error(&self, text: &str) -> PlayerError {
        PlayerError::technical(self.printable(text))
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
