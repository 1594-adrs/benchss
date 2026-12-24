//! Language models as players: the Anthropic API, OpenAI-compatible APIs and a text protocol for
//! models without tool calling.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod http;
mod protocol;

use std::pin::Pin;
use std::sync::Arc;

use benchss_arena::{Player, PlayerError, Turn, intro, turn_prompt};
use benchss_rules::RuleSet;
use serde_json::Value;

use crate::http::Http;

const NUDGE: &str = "Call move to finish your turn.";
const MAX_SILENT_REPLIES: u32 = 3;

/// How to talk to the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// The Anthropic Messages API.
    Anthropic,
    /// An OpenAI-compatible chat completions API with tool calling.
    OpenAi,
    /// The same API without tool calling: the model writes one command per reply.
    Text,
}

/// Which model to play with. It has no `Debug` so that the key cannot reach a log.
#[derive(Clone)]
pub struct LlmConfig {
    /// How to talk to the model.
    pub protocol: Protocol,
    /// The API root, such as `https://api.anthropic.com` or `http://localhost:11434/v1`.
    pub base_url: String,
    /// The model id.
    pub model: String,
    /// The API key, if the server needs one.
    pub api_key: Option<String>,
    /// Reasoning effort, such as `medium`; `None` leaves it to the server.
    pub effort: Option<String>,
    /// Whether the conversation continues from turn to turn; if not, each turn starts a new one.
    pub keep_history: bool,
}

/// Why a player could not be created.
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    /// The base URL is not an HTTP URL.
    #[error("invalid base URL \"{0}\"")]
    InvalidUrl(String),
    /// The address holds a user name or password, which would be saved with the match.
    #[error("the address must not hold a user name or password")]
    Credentials,
    /// The API key would travel unencrypted to another computer.
    #[error("the address must start with https:// to send a key to another computer")]
    ExposedKey,
    /// The API key has characters that cannot go in a header.
    #[error("the API key has invalid characters")]
    InvalidKey,
    /// The HTTP client could not start.
    #[error("cannot start the HTTP client: {0}")]
    Client(String),
}

/// A language model playing one match.
pub struct LlmPlayer {
    protocol: Protocol,
    model: String,
    effort: Option<String>,
    keep_history: bool,
    rules: Arc<RuleSet>,
    http: Http,
    messages: Vec<Value>,
}

/// Why a request got no reply to act on.
enum Failed {
    /// The conversation is longer than the model can read; the server's words.
    ContextFull(String),
    /// Anything else, which ends the turn.
    Turn(PlayerError),
}

impl Failed {
    fn message(&self) -> &str {
        match self {
            Failed::ContextFull(message) => message,
            Failed::Turn(error) => &error.message,
        }
    }
}

impl From<Failed> for PlayerError {
    fn from(failed: Failed) -> PlayerError {
        match failed {
            Failed::ContextFull(message) => PlayerError::technical(message),
            Failed::Turn(error) => error,
        }
    }
}

/// One tool call asked for by the model.
struct Call {
    id: String,
    name: String,
    args: Value,
}

/// A model reply: what to show, what to run and the message to send back in the history.
struct Reply {
    said: Vec<String>,
    calls: Vec<Call>,
    message: Value,
}

impl LlmPlayer {
    /// A player for one match with `rules`; no request is sent yet.
    pub fn new(config: LlmConfig, rules: Arc<RuleSet>) -> Result<LlmPlayer, LlmError> {
        Ok(LlmPlayer {
            http: Http::new(config.protocol, &config.base_url, config.api_key)?,
            protocol: config.protocol,
            model: config.model,
            effort: config.effort,
            keep_history: config.keep_history,
            rules,
            messages: Vec::new(),
        })
    }

    async fn play(&mut self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        if !self.keep_history {
            self.messages.clear();
        }
        let before = self.messages.clone();
        let played = self.converse(turn).await;
        if played.is_err() {
            self.messages = before;
        }
        played
    }

    async fn ask(&self, intro: &str, turn: &mut Turn<'_>) -> Result<Reply, Failed> {
        let effort = self.effort.as_deref();
        let body = self
            .protocol
            .request(&self.model, effort, intro, &self.messages);
        let response = self.http.post(&body, turn).await?;
        self.protocol.reply(&response).map_err(|failed| {
            let Failed::Turn(error) = failed else {
                return failed;
            };
            Failed::Turn(PlayerError {
                message: self.http.printable(&error.message),
                ..error
            })
        })
    }

    async fn converse(&mut self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        let intro = intro(&self.rules, turn.color(), turn.limits());
        self.protocol
            .push_user(&mut self.messages, &turn_prompt(turn));
        let mut silent = 0;
        let mut started_over = false;
        while !turn.over() {
            let spent = turn.spent();
            let reply = match self.ask(&intro, turn).await {
                Err(Failed::ContextFull(_)) if !started_over => {
                    started_over = true;
                    turn.give_back(turn.spent().saturating_sub(spent));
                    self.messages.clear();
                    self.protocol
                        .push_user(&mut self.messages, &turn_prompt(turn));
                    continue;
                }
                reply => reply?,
            };
            for text in reply.said.iter().filter(|text| !text.trim().is_empty()) {
                turn.say(text);
            }
            // The Anthropic API rejects an empty message in the history.
            if reply.message["content"] != Value::Array(Vec::new()) {
                self.messages.push(reply.message);
            }
            if reply.calls.is_empty() {
                silent += 1;
                if silent == MAX_SILENT_REPLIES {
                    return Ok(());
                }
                self.protocol.push_user(&mut self.messages, NUDGE);
                continue;
            }
            let results: Vec<(String, String)> = reply
                .calls
                .into_iter()
                .map(|call| (call.id, turn.call(&call.name, &call.args)))
                .collect();
            self.protocol.push_results(&mut self.messages, results);
        }
        Ok(())
    }
}

impl Player for LlmPlayer {
    fn name(&self) -> &str {
        &self.model
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        Box::pin(self.play(turn))
    }
}
