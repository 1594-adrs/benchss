use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use benchss_arena::{Limits, Player, Seat};
use benchss_harness_players::{ClaudeCodeConfig, ClaudeCodePlayer, ExternalServer};
use benchss_llm_players::{LlmConfig, LlmPlayer, Protocol};
use benchss_rules::RuleSet;
use benchss_uci_players::{Search, UciConfig, UciPlayer};
use serde::{Deserialize, Serialize};
use tauri::Window;
use tauri_plugin_dialog::DialogExt;
use tokio::sync::mpsc::UnboundedSender;

use crate::human::{HumanInput, HumanPlayer};
use crate::named::NamedPlayer;
use crate::session::Message;

#[derive(Deserialize)]
pub struct MatchConfig {
    pub variant_json: Option<String>,
    pub white: SeatConfig,
    pub black: SeatConfig,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct SeatConfig {
    /// What the user calls this player, instead of the name it gives itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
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
        /// `None` finds it in the PATH.
        #[serde(default)]
        path: Option<PathBuf>,
        model: Option<String>,
        effort: Option<String>,
    },
    /// An agent that the user runs and connects.
    External,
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

/// Asks for the program of a player; `None` if the user cancels.
#[tauri::command(async)]
pub fn pick_program(window: Window, title: &str) -> Option<PathBuf> {
    let mut dialog = window.dialog().file().set_parent(&window).set_title(title);
    if cfg!(windows) {
        dialog = dialog
            .add_filter("Programs", &["exe", "bat", "cmd"])
            .add_filter("All files", &["*"]);
    }
    dialog.blocking_pick_file()?.into_path().ok()
}

fn is_variable_name(name: &str) -> bool {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    name.bytes().all(word) && !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())
}

impl SeatConfig {
    pub fn is_human(&self) -> bool {
        matches!(self.player, PlayerConfig::Human)
    }

    pub fn is_external(&self) -> bool {
        matches!(self.player, PlayerConfig::External)
    }

    /// Builds the player. `external` is the server of an external agent, where one can play.
    pub async fn seat(
        self,
        rules: &Arc<RuleSet>,
        human_turns: &UnboundedSender<Message>,
        external: Option<&ExternalServer>,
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
                    Some(name) => Some(std::env::var(&name).map_err(
                        |_| "The environment variable for the key is not set. Set it and restart Benchss.",
                    )?),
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
            PlayerConfig::ClaudeCode {
                path,
                model,
                effort,
            } => {
                let given = path.is_some();
                let config = ClaudeCodeConfig {
                    path: path.unwrap_or_else(|| "claude".into()),
                    model,
                    effort,
                };
                let player = ClaudeCodePlayer::new(config, rules.clone());
                player.check().map_err(|error| {
                    if given {
                        format!("That Claude Code file cannot be used: {error}")
                    } else {
                        "Claude Code was not found. Install it, or choose its file under Options and limits per turn.".into()
                    }
                })?;
                Box::new(player)
            }
            PlayerConfig::External => {
                let server = external.ok_or("An external agent cannot play tournaments.")?;
                let turns = human_turns.clone();
                Box::new(server.player(move |color| {
                    let _ = turns.send(Message::TurnTaken { color });
                }))
            }
        };
        let player = match self.name {
            Some(name) if !name.trim().is_empty() => Box::new(NamedPlayer { name, player }),
            _ => player,
        };
        let limits = Limits {
            tool_calls: self.limits.tool_calls,
            simulations: self.limits.simulations,
            turn_time: self.limits.turn_seconds.map(Duration::from_secs),
        };
        Ok((Seat { player, limits }, inputs))
    }
}
