//! UCI engines as players: runs any UCI engine as a child process and plays it in the arena.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use benchss_arena::{Player, PlayerError, Turn};
use benchss_rules::{Game, Move, RuleSet};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const HANDSHAKE_TIME: Duration = Duration::from_secs(10);
const MAX_LINE: u64 = 64 * 1024;

/// How long the engine searches each turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    /// Search for this long; keep it below the turn time of the player's limits.
    MoveTime(Duration),
    /// Search to this depth.
    Depth(u32),
    /// Search this many nodes.
    Nodes(u64),
}

/// How to run an engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UciConfig {
    /// The engine executable.
    pub path: PathBuf,
    /// UCI options as name and value, sent in order, such as ("Skill Level", "5").
    pub options: Vec<(String, String)>,
    /// How long to search each turn.
    pub search: Search,
}

/// Why an engine could not start.
#[derive(Debug, thiserror::Error)]
pub enum UciError {
    /// The executable could not be run.
    #[error("cannot run the engine: {0}")]
    Spawn(io::Error),
    /// The variant file could not be written.
    #[error("cannot write the variant file: {0}")]
    Io(io::Error),
    /// The engine closed its input or output.
    #[error("the engine exited")]
    Exited,
    /// The engine sent more than 64 KB without a line break.
    #[error("the engine sent a line over 64 KB")]
    LineTooLong,
    /// The engine did not answer the handshake within 10 seconds.
    #[error("the engine did not answer within 10 seconds")]
    HandshakeTimeout,
    /// The engine does not have this option, or its text contains a line break.
    #[error("invalid engine option \"{0}\"")]
    InvalidOption(String),
    /// The variant has new pieces and the engine cannot load it.
    #[error("the engine does not support this variant")]
    VariantUnsupported,
}

/// A UCI engine playing one match; its process dies when the player is dropped.
#[derive(Debug)]
pub struct UciPlayer {
    name: String,
    config: UciConfig,
    rules: Arc<RuleSet>,
    engine: Engine,
    exited: bool,
}

impl UciPlayer {
    /// Runs the engine and prepares it for a match with `rules`.
    pub async fn start(config: UciConfig, rules: &Arc<RuleSet>) -> Result<UciPlayer, UciError> {
        tokio::time::timeout(HANDSHAKE_TIME, UciPlayer::handshake(config, rules))
            .await
            .unwrap_or(Err(UciError::HandshakeTimeout))
    }

    async fn handshake(config: UciConfig, rules: &Arc<RuleSet>) -> Result<UciPlayer, UciError> {
        let folder = needs_variant_file(rules).then(std::env::temp_dir);
        let mut engine = Engine::spawn(&config.path, folder.as_deref())?;
        engine.send("uci").await?;
        let mut name = None;
        let mut offered = Vec::new();
        loop {
            let line = engine.line().await?;
            if line == "uciok" {
                break;
            } else if let Some(text) = line.strip_prefix("id name ") {
                name = Some(text.trim().to_owned());
            } else if let Some(option) = line.strip_prefix("option name ") {
                let end = option.find(" type ").unwrap_or(option.len());
                offered.push(option[..end].trim().to_lowercase());
            }
        }
        let offers = |option: &str| offered.contains(&option.to_lowercase());

        for (option, value) in &config.options {
            if !offers(option) || value.contains(['\r', '\n']) {
                return Err(UciError::InvalidOption(option.clone()));
            }
            engine
                .send(&format!("setoption name {option} value {value}"))
                .await?;
        }
        let ini = if let Some(folder) = &folder {
            if !offers("VariantPath") || !offers("UCI_Variant") {
                return Err(UciError::VariantUnsupported);
            }
            let ini = VariantFile::write(folder, rules)?;
            let variant = rules.fairy_variant();
            let file = ini.0.file_name().unwrap_or_default().display();
            engine
                .send(&format!("setoption name VariantPath value {file}"))
                .await?;
            engine
                .send(&format!("setoption name UCI_Variant value {variant}"))
                .await?;
            Some((ini, format!("info string variant {variant} ")))
        } else {
            None
        };
        engine.send("ucinewgame").await?;
        engine.send("isready").await?;
        let mut variant_loaded = false;
        loop {
            let line = engine.line().await?;
            if line == "readyok" {
                break;
            }
            variant_loaded |= ini
                .as_ref()
                .is_some_and(|(_, loaded)| line.starts_with(loaded));
        }
        if ini.is_some() && !variant_loaded {
            return Err(UciError::VariantUnsupported);
        }
        let name = name.unwrap_or_else(|| {
            let stem = config.path.file_stem().unwrap_or_default();
            stem.to_string_lossy().into_owned()
        });
        Ok(UciPlayer {
            name,
            config,
            rules: rules.clone(),
            engine,
            exited: false,
        })
    }

    async fn play(&mut self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        let technical = |error: UciError| PlayerError::technical(error.to_string());
        if self.exited {
            let start = UciPlayer::start(self.config.clone(), &self.rules);
            *self = start.await.map_err(technical)?;
        }
        let (best, info) = match self.search(turn.game()).await {
            Ok(answer) => answer,
            Err(error) => {
                self.exited = true;
                return Err(technical(error));
            }
        };
        if let Some(info) = info {
            turn.say(&info);
        }
        let mv: Move = best
            .parse()
            .map_err(|_| PlayerError::new(format!("the engine answered bestmove {best}")))?;
        turn.play(mv).map_err(|error| {
            PlayerError::new(format!("the engine answered bestmove {best}: {error}"))
        })
    }

    /// The engine's move and its last scored `info` line.
    async fn search(&mut self, game: &Game) -> Result<(String, Option<String>), UciError> {
        let mut position = format!("position fen {}", game.start().to_fen());
        if !game.moves().is_empty() {
            position.push_str(" moves");
            for mv in game.moves() {
                position.push_str(&format!(" {mv}"));
            }
        }
        self.engine.send(&position).await?;
        let go = match self.config.search {
            Search::MoveTime(time) => format!("go movetime {}", time.as_millis()),
            Search::Depth(depth) => format!("go depth {depth}"),
            Search::Nodes(nodes) => format!("go nodes {nodes}"),
        };
        self.engine.send(&go).await?;

        let mut info = None;
        loop {
            let line = self.engine.line().await?;
            if line.starts_with("info ") && line.contains(" score ") {
                info = Some(line);
            } else if let Some(best) = line.strip_prefix("bestmove") {
                let best = best.split_whitespace().next().unwrap_or("");
                return Ok((best.to_owned(), info));
            }
        }
    }
}

impl Player for UciPlayer {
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

#[derive(Debug)]
struct Engine {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    _process: Child,
}

impl Engine {
    /// Runs the engine, inside `folder` if given: engines cannot open paths with non-ASCII letters.
    fn spawn(path: &Path, folder: Option<&Path>) -> Result<Engine, UciError> {
        let is_bare_name = path.components().count() == 1;
        let mut command = if is_bare_name {
            Command::new(path)
        } else {
            Command::new(std::path::absolute(path).map_err(UciError::Spawn)?)
        };
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut process = command.spawn().map_err(UciError::Spawn)?;
        let stdin = process.stdin.take().ok_or(UciError::Exited)?;
        let stdout = process.stdout.take().ok_or(UciError::Exited)?;
        Ok(Engine {
            stdin,
            stdout: BufReader::new(stdout),
            _process: process,
        })
    }

    async fn send(&mut self, line: &str) -> Result<(), UciError> {
        self.stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .map_err(|_| UciError::Exited)
    }

    async fn line(&mut self) -> Result<String, UciError> {
        let mut bytes = Vec::new();
        let mut limited = (&mut self.stdout).take(MAX_LINE);
        match limited.read_until(b'\n', &mut bytes).await {
            Ok(0) | Err(_) => Err(UciError::Exited),
            Ok(_) if limited.limit() == 0 && !bytes.ends_with(b"\n") => Err(UciError::LineTooLong),
            Ok(_) => Ok(String::from_utf8_lossy(&bytes).trim().to_owned()),
        }
    }
}

fn needs_variant_file(rules: &RuleSet) -> bool {
    let mut promotion: Vec<char> = rules.promotion().iter().map(|l| l.to_char()).collect();
    promotion.sort();
    !rules.custom_pieces().is_empty() || promotion != ['b', 'n', 'q', 'r']
}

struct VariantFile(PathBuf);

impl VariantFile {
    fn write(dir: &Path, rules: &RuleSet) -> Result<VariantFile, UciError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let file = VariantFile(dir.join(format!(
            "benchss-{}-{}.ini",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        std::fs::write(&file.0, rules.to_fairy_ini()).map_err(UciError::Io)?;
        Ok(file)
    }
}

impl Drop for VariantFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_file_is_removed_and_reports_errors() {
        let rules = RuleSet::standard();
        let file = VariantFile::write(&std::env::temp_dir(), &rules).unwrap();
        let path = file.0.clone();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            rules.to_fairy_ini()
        );
        drop(file);
        assert!(!path.exists());
        assert!(matches!(
            VariantFile::write(Path::new("no-such-directory"), &rules),
            Err(UciError::Io(_))
        ));
    }
}
