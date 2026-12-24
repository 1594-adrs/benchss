use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use benchss_arena::{Limits, Player, Seat};
use benchss_harness_players::{ClaudeCodeConfig, ClaudeCodePlayer};
use benchss_llm_players::{LlmConfig, LlmPlayer, Protocol};
use benchss_rules::RuleSet;
use benchss_uci_players::{Search, UciConfig, UciPlayer};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;

use crate::human::{HumanInput, HumanPlayer};
use crate::session::Message;

#[derive(Deserialize)]
pub struct MatchConfig {
    pub variant_json: Option<String>,
    pub white: SeatConfig,
    pub black: SeatConfig,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct SeatConfig {
    player: PlayerConfig,
    limits: LimitsConfig,
}

#[derive(Clone, Deserialize, Serialize)]
struct LimitsConfig {
    tool_calls: u32,
    simulations: u32,
    turn_seconds: Option<u64>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum PlayerConfig {
    Human,
    Uci {
        path: PathBuf,
        options: Vec<(String, String)>,
        search: SearchConfig,
    },
    Llm {
        protocol: ProtocolConfig,
        base_url: String,
        model: String,
        key_variable: Option<String>,
        effort: Option<String>,
        keep_history: bool,
    },
    ClaudeCode {
        model: Option<String>,
        effort: Option<String>,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SearchConfig {
    Milliseconds(u64),
    Depth(u32),
    Nodes(u64),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ProtocolConfig {
    Anthropic,
    OpenAi,
    Text,
}

pub fn rules(variant_json: Option<&str>) -> Result<Arc<RuleSet>, String> {
    match variant_json {
        Some(json) => RuleSet::from_json(json).map_err(|error| error.to_string()),
        None => Ok(RuleSet::standard()),
    }
}

fn is_variable_name(name: &str) -> bool {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    name.bytes().all(word) && !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())
}

impl SeatConfig {
    pub async fn seat(
        self,
        rules: &Arc<RuleSet>,
        human_turns: &UnboundedSender<Message>,
    ) -> Result<(Seat, Option<UnboundedSender<HumanInput>>), String> {
        let mut inputs = None;
        let player: Box<dyn Player> = match self.player {
            PlayerConfig::Human => {
                let (player, sender) = HumanPlayer::new(human_turns.clone());
                inputs = Some(sender);
                Box::new(player)
            }
            PlayerConfig::Uci {
                path,
                options,
                search,
            } => {
                let search = match search {
                    SearchConfig::Milliseconds(ms) => Search::MoveTime(Duration::from_millis(ms)),
                    SearchConfig::Depth(depth) => Search::Depth(depth),
                    SearchConfig::Nodes(nodes) => Search::Nodes(nodes),
                };
                let config = UciConfig {
                    path,
                    options,
                    search,
                };
                let player = UciPlayer::start(config, rules).await;
                Box::new(player.map_err(|error| error.to_string())?)
            }
            PlayerConfig::Llm {
                protocol,
                base_url,
                model,
                key_variable,
                effort,
                keep_history,
            } => {
                let api_key = match key_variable {
                    // It may be the key itself, so the message must not repeat it.
                    Some(name) if !is_variable_name(&name) => {
                        return Err("Write the name of the environment variable that holds the key, not the key itself.".into());
                    }
                    Some(name) => Some(std::env::var(&name).map_err(|_| {
                        format!("The environment variable {name} is not set. Set it and restart Benchss.")
                    })?),
                    None => None,
                };
                let config = LlmConfig {
                    protocol: match protocol {
                        ProtocolConfig::Anthropic => Protocol::Anthropic,
                        ProtocolConfig::OpenAi => Protocol::OpenAi,
                        ProtocolConfig::Text => Protocol::Text,
                    },
                    base_url,
                    model,
                    api_key,
                    effort,
                    keep_history,
                };
                let player = LlmPlayer::new(config, rules.clone());
                Box::new(player.map_err(|error| error.to_string())?)
            }
            PlayerConfig::ClaudeCode { model, effort } => {
                let config = ClaudeCodeConfig {
                    path: "claude".into(),
                    model,
                    effort,
                };
                Box::new(ClaudeCodePlayer::new(config, rules.clone()))
            }
        };
        let limits = Limits {
            tool_calls: self.limits.tool_calls,
            simulations: self.limits.simulations,
            turn_time: self.limits.turn_seconds.map(Duration::from_secs),
        };
        Ok((Seat { player, limits }, inputs))
    }
}
