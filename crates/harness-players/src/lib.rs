//! Claude Code as a player: each turn runs one `claude -p` that plays through a local MCP server.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod mcp;

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use benchss_arena::{Player, PlayerError, Turn, intro, turn_prompt};
use benchss_rules::RuleSet;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::mcp::Server;

const SETTLE_TIME: Duration = Duration::from_millis(100);

/// How to run Claude Code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeCodeConfig {
    /// The executable; `claude` finds it in the PATH.
    pub path: PathBuf,
    /// The model, or `None` for Claude Code's default.
    pub model: Option<String>,
    /// The effort level, or `None` for the default.
    pub effort: Option<String>,
}

/// Claude Code playing one match with the user's own sign-in.
#[derive(Debug)]
pub struct ClaudeCodePlayer {
    name: String,
    config: ClaudeCodeConfig,
    rules: Arc<RuleSet>,
}

impl ClaudeCodePlayer {
    /// A player for one match with `rules`; nothing runs until its first turn.
    pub fn new(config: ClaudeCodeConfig, rules: Arc<RuleSet>) -> ClaudeCodePlayer {
        let name = match &config.model {
            Some(model) => format!("Claude Code ({model})"),
            None => "Claude Code".to_owned(),
        };
        ClaudeCodePlayer {
            name,
            config,
            rules,
        }
    }

    fn command(&self, intro: &str, server: &Server) -> Command {
        let mut command = Command::new(&self.config.path);
        command
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            .args(["--mcp-config", &server.config()])
            .args(["--strict-mcp-config", "--restricted", "--tools", ""])
            .args(["--allowedTools", "mcp__chess__*"])
            .args(["--no-session-persistence", "--system-prompt", intro])
            .current_dir(std::env::temp_dir())
            .env_remove("CLAUDECODE")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(model) = &self.config.model {
            command.args(["--model", model]);
        }
        if let Some(effort) = &self.config.effort {
            command.args(["--effort", effort]);
        }
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }

    async fn play(&self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        let io_error =
            |error: io::Error| PlayerError::technical(format!("cannot run Claude Code: {error}"));
        let mut server = Server::start().await.map_err(io_error)?;
        let intro = intro(&self.rules, turn.color(), turn.limits());
        let mut process = self.command(&intro, &server).spawn().map_err(io_error)?;
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) = (
            process.stdin.take(),
            process.stdout.take(),
            process.stderr.take(),
        ) else {
            return Err(PlayerError::technical("Claude Code has no output"));
        };
        // A process that exits early closes its input; its own error says more than this one.
        let _ = stdin.write_all(turn_prompt(turn).as_bytes()).await;
        drop(stdin);
        let complaint = tokio::spawn(async move {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes).await;
            String::from_utf8_lossy(&bytes).trim().to_owned()
        });

        let mut lines = BufReader::new(stdout).lines();
        let mut failure = None;
        while !turn.over() {
            tokio::select! {
                biased;
                line = lines.next_line() => match line {
                    Ok(Some(line)) => read_output(&line, turn, &mut failure),
                    Ok(None) | Err(_) => {
                        let status = process.wait().await.map_err(io_error)?;
                        if status.success() && failure.is_none() {
                            return Ok(());
                        }
                        let complaint = complaint.await.unwrap_or_default();
                        let reason = failure
                            .or(Some(complaint).filter(|text| !text.is_empty()))
                            .unwrap_or_else(|| status.to_string());
                        return Err(PlayerError::technical(format!("Claude Code failed: {reason}")));
                    }
                },
                request = server.next() => {
                    // Output and requests travel apart: words said before a call can arrive after it.
                    while let Ok(Ok(Some(line))) = timeout(SETTLE_TIME, lines.next_line()).await {
                        read_output(&line, turn, &mut failure);
                    }
                    request.answer(turn);
                }
            }
        }
        Ok(())
    }
}

impl Player for ClaudeCodePlayer {
    fn name(&self) -> &str {
        &self.name
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        Box::pin(self.play(turn))
    }
}

fn read_output(line: &str, turn: &mut Turn<'_>, failure: &mut Option<String>) {
    let event: Value = serde_json::from_str(line).unwrap_or_default();
    if event["type"] == "result" && event["is_error"] == true {
        let reason = event["result"].as_str().unwrap_or("unknown error");
        *failure = Some(reason.to_owned());
    }
    if event["type"] != "assistant" {
        return;
    }
    for block in event["message"]["content"].as_array().into_iter().flatten() {
        let text = block["text"].as_str().or(block["thinking"].as_str());
        if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
            turn.say(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn api_keys_do_not_replace_the_users_sign_in() {
        let config = ClaudeCodeConfig {
            path: "claude".into(),
            model: None,
            effort: None,
        };
        let player = ClaudeCodePlayer::new(config, RuleSet::standard());
        let command = player.command("", &Server::start().await.unwrap());
        for name in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"] {
            let removed =
                |(key, value): (&std::ffi::OsStr, Option<_>)| key == name && value.is_none();
            assert!(command.as_std().get_envs().any(removed), "{name}");
        }
    }
}
