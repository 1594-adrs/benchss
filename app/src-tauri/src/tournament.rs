use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use benchss_arena::{Event, ForfeitReason, Match, MatchRecord, MatchResult, Seat};
use benchss_rules::{Color, RuleSet};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::{Notify, watch};

use crate::activity::Activity;
use crate::config::{SeatConfig, rules};
use crate::session::{Message, Sink, Variant, describe, forward};

/// How uci-players words a forfeit for an answer that is not a legal move.
const ILLEGAL_ENGINE_MOVE: &str = "the engine answered bestmove ";

#[derive(Clone, Deserialize, Serialize)]
pub struct Entrant {
    name: String,
    seat: SeatConfig,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Config {
    variant_json: Option<String>,
    players: Vec<Entrant>,
    games_per_pair: usize,
}

impl Config {
    fn validate(&self) -> Result<Arc<RuleSet>, String> {
        if !(2..=12).contains(&self.players.len()) {
            return Err("A tournament needs 2 to 12 players.".into());
        }
        if !(1..=20).contains(&self.games_per_pair) {
            return Err("Each pair plays 1 to 20 matches.".into());
        }
        let mut names = HashSet::new();
        for Entrant { name, seat } in &self.players {
            let name = name.trim();
            if name.is_empty() {
                return Err("Every player needs a name.".into());
            }
            if !names.insert(name) {
                return Err(format!("Two players are called {name}. Names must differ."));
            }
            let seat = serde_json::to_value(seat).map_err(|error| error.to_string())?;
            let kind = match seat["player"]["kind"].as_str() {
                Some("human") => "human",
                Some("external") => "an external agent",
                _ => continue,
            };
            return Err(format!(
                "{name} is {kind}. Tournaments are for automatic players."
            ));
        }
        match &self.variant_json {
            Some(json) => RuleSet::from_saved_json(json).map_err(|error| error.to_string()),
            None => Ok(RuleSet::standard()),
        }
    }
}

/// Players by their position in the configuration.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pairing {
    white: usize,
    black: usize,
}

/// Every match in playing order: in each round every pair meets once, then swaps colors.
fn schedule(players: usize, games_per_pair: usize) -> Vec<Pairing> {
    let mut schedule = Vec::new();
    for round in 0..games_per_pair {
        for first in 0..players {
            for second in first + 1..players {
                let (white, black) = if (first + second + round) % 2 == 1 {
                    (first, second)
                } else {
                    (second, first)
                };
                schedule.push(Pairing { white, black });
            }
        }
    }
    schedule
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Side {
    illegal_moves: u32,
    timed_turns: u64,
    ms: u64,
}

/// What the table needs from a finished match; the sides go White first.
#[derive(Clone, Debug, PartialEq)]
struct Score {
    result: MatchResult,
    sides: [Side; 2],
}

fn side(color: Color) -> usize {
    usize::from(color == Color::Black)
}

impl Score {
    /// `None` if the match was stopped or has no end.
    fn new(record: &MatchRecord) -> Option<Score> {
        let result = record.result()?.clone();
        if result == MatchResult::Stopped {
            return None;
        }
        let mut sides = [Side::default(); 2];
        for event in &record.events {
            match event {
                Event::ToolCalled {
                    color,
                    name,
                    result,
                    ..
                } if name.trim().eq_ignore_ascii_case("move") && result.starts_with("error:") => {
                    sides[side(*color)].illegal_moves += 1;
                }
                Event::Moved {
                    color,
                    ms: Some(ms),
                    ..
                } => {
                    sides[side(*color)].timed_turns += 1;
                    sides[side(*color)].ms += ms;
                }
                _ => {}
            }
        }
        if let MatchResult::Forfeit {
            loser,
            reason: ForfeitReason::PlayerError(error),
        } = &result
            && error.starts_with(ILLEGAL_ENGINE_MOVE)
        {
            sides[side(*loser)].illegal_moves += 1;
        }
        Some(Score { result, sides })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Row {
    player: usize,
    rank: usize,
    points: f64,
    played: u32,
    wins: u32,
    draws: u32,
    losses: u32,
    illegal_moves: u32,
    forfeits: u32,
    average_ms: Option<u64>,
}

fn table(players: usize, schedule: &[Pairing], scores: &[Option<Score>]) -> Vec<Row> {
    let mut rows = vec![Row::default(); players];
    let mut times = vec![Side::default(); players];
    for (pairing, score) in schedule.iter().zip(scores) {
        let Some(score) = score else { continue };
        for (color, player) in [(Color::White, pairing.white), (Color::Black, pairing.black)] {
            let row = &mut rows[player];
            row.played += 1;
            match score.result.winner() {
                Some(winner) if winner == color => row.wins += 1,
                Some(_) => row.losses += 1,
                None => row.draws += 1,
            }
            if matches!(&score.result, MatchResult::Forfeit { loser, .. } if *loser == color) {
                row.forfeits += 1;
            }
            let played = score.sides[side(color)];
            row.illegal_moves += played.illegal_moves;
            times[player].timed_turns += played.timed_turns;
            times[player].ms += played.ms;
        }
    }
    for (player, row) in rows.iter_mut().enumerate() {
        row.player = player;
        row.points = f64::from(row.wins) + f64::from(row.draws) / 2.0;
        row.average_ms = times[player].ms.checked_div(times[player].timed_turns);
    }
    let merit = |row: &Row| (2 * row.wins + row.draws, row.wins);
    rows.sort_by_key(|row| std::cmp::Reverse(merit(row)));
    for index in 0..rows.len() {
        rows[index].rank = if index > 0 && merit(&rows[index]) == merit(&rows[index - 1]) {
            rows[index - 1].rank
        } else {
            index + 1
        };
    }
    rows
}

struct Tournament {
    folder: PathBuf,
    config: Config,
    rules: Arc<RuleSet>,
    schedule: Vec<Pairing>,
    scores: Vec<Option<Score>>,
    damaged: Vec<usize>,
}

impl Tournament {
    fn create(folder: PathBuf, config: Config) -> Result<Tournament, String> {
        config.validate()?;
        let failed = |error| format!("The tournament could not be saved: {error}");
        std::fs::create_dir_all(&folder).map_err(failed)?;
        write(&folder.join("tournament.json"), &config).map_err(failed)?;
        Tournament::load(folder)
    }

    fn load(folder: PathBuf) -> Result<Tournament, String> {
        let config = read_config(&folder)?;
        let rules = config.validate()?;
        let schedule = schedule(config.players.len(), config.games_per_pair);
        let mut scores = Vec::new();
        let mut damaged = Vec::new();
        for n in 1..=schedule.len() {
            let score = match std::fs::read(match_file(&folder, n)) {
                Ok(bytes) => {
                    let record = serde_json::from_slice(&bytes).ok();
                    let score = record.as_ref().and_then(Score::new);
                    if score.is_none() {
                        damaged.push(n);
                    }
                    score
                }
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => return Err(format!("Match {n} cannot be read: {error}")),
            };
            scores.push(score);
        }
        Ok(Tournament {
            folder,
            config,
            rules,
            schedule,
            scores,
            damaged,
        })
    }

    fn report(&self) -> Report {
        let games = self.schedule.iter().zip(&self.scores);
        Report {
            id: folder_name(&self.folder),
            variant: describe(&self.rules),
            players: self.config.players.clone(),
            games: games
                .map(|(pairing, score)| Game {
                    white: pairing.white,
                    black: pairing.black,
                    result: score.as_ref().map(|score| score.result.clone()),
                })
                .collect(),
            table: table(self.config.players.len(), &self.schedule, &self.scores),
            damaged: self.damaged.clone(),
        }
    }

    /// The record of a match without moves, forfeited by a player that could not start.
    fn forfeited(&self, index: usize, loser: Color, error: String) -> MatchRecord {
        let Pairing { white, black } = self.schedule[index];
        let name = |player: usize| self.config.players[player].name.clone();
        let started = Event::Started {
            variant: self.rules.name().to_owned(),
            variant_json: self.rules.to_json(),
            start_fen: self.rules.start().to_fen(),
            white: name(white),
            black: name(black),
        };
        let paused = Event::Paused {
            color: loser,
            error: error.clone(),
        };
        let reason = ForfeitReason::PlayerError(error);
        let result = MatchResult::Forfeit { loser, reason };
        MatchRecord {
            events: vec![started, paused, Event::Ended { result }],
        }
    }
}

impl Entrant {
    async fn seat(
        &self,
        rules: &Arc<RuleSet>,
        asks: &UnboundedSender<Message>,
    ) -> Result<Seat, String> {
        let seat = self.seat.clone().seat(rules, asks, None).await;
        let (seat, _) = seat.map_err(|error| format!("{} could not start: {error}", self.name))?;
        Ok(seat)
    }
}

#[derive(Serialize)]
pub struct Report {
    id: String,
    variant: Variant,
    players: Vec<Entrant>,
    games: Vec<Game>,
    table: Vec<Row>,
    damaged: Vec<usize>,
}

#[derive(Serialize)]
struct Game {
    white: usize,
    black: usize,
    result: Option<MatchResult>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Update {
    Report {
        report: Report,
    },
    Playing {
        n: usize,
    },
    Event {
        event: Event,
    },
    /// A failure between turns; `loser` is the player that could not start, if that was it.
    Paused {
        error: String,
        loser: Option<Color>,
    },
    Finished,
}

type Updates = Arc<dyn Fn(Update) + Send + Sync>;

struct Run {
    tournament: Tournament,
    stop: watch::Receiver<bool>,
    answers: Answers,
    updates: Updates,
}

/// Why a match gave no record.
struct Failure {
    error: String,
    loser: Option<Color>,
}

/// How the user ended a pause between turns.
enum Answer {
    Retry,
    Forfeit,
    Stop,
}

impl Run {
    async fn play(mut self) {
        self.play_missing().await;
        (self.updates)(Update::Finished);
    }

    async fn play_missing(&mut self) {
        self.report();
        for index in 0..self.tournament.schedule.len() {
            if self.tournament.scores[index].is_some() {
                continue;
            }
            let n = index + 1;
            let record = loop {
                (self.updates)(Update::Playing { n });
                match self.play_match(index).await {
                    Ok(Some(record)) => break record,
                    Ok(None) => return,
                    Err(Failure { error, loser }) => {
                        match (self.pause(error.clone(), loser).await, loser) {
                            (Answer::Stop, _) => return,
                            (Answer::Forfeit, Some(loser)) => {
                                break self.tournament.forfeited(index, loser, error);
                            }
                            _ => {}
                        }
                    }
                }
            };
            let Some(score) = Score::new(&record) else {
                return;
            };
            while let Err(error) = write(&match_file(&self.tournament.folder, n), &record) {
                let error = format!("Match {n} could not be saved: {error}");
                if let Answer::Stop = self.pause(error, None).await {
                    return;
                }
            }
            self.tournament.scores[index] = Some(score);
            self.tournament.damaged.retain(|&damaged| damaged != n);
            self.report();
        }
    }

    fn report(&self) {
        let report = self.tournament.report();
        (self.updates)(Update::Report { report });
    }

    /// Plays one match with new players; `None` if it was stopped before it began.
    async fn play_match(&self, index: usize) -> Result<Option<MatchRecord>, Failure> {
        let mut stop = self.stop.clone();
        let pairing = self.tournament.schedule[index];
        let (asks, human_turns) = unbounded_channel();
        let seats = async {
            let Tournament { config, rules, .. } = &self.tournament;
            let seat = async |player: usize, color| {
                let seat = config.players[player].seat(rules, &asks).await;
                seat.map_err(|error| Failure {
                    error,
                    loser: Some(color),
                })
            };
            let white = seat(pairing.white, Color::White).await?;
            let black = seat(pairing.black, Color::Black).await?;
            Ok::<_, Failure>((white, black))
        };
        let (white, black) = tokio::select! {
            biased;
            () = stopped(&mut stop) => return Ok(None),
            seats = seats => seats?,
        };
        let mut game = Match::new(self.tournament.rules.start(), white, black);
        let retrier = game.retrier();
        let stopper = game.stopper();
        let updates = self.updates.clone();
        let sink: Sink = Box::new(move |message| {
            if let Message::Event { event } = message {
                updates(Update::Event { event });
            }
        });
        let events = game.events();
        let running = tauri::async_runtime::spawn(game.run());
        let mut forwarding = pin!(forward(events, human_turns, &sink));
        let mut stopping = false;
        loop {
            tokio::select! {
                () = stopped(&mut stop), if !stopping => {
                    stopper.stop();
                    stopping = true;
                }
                () = self.answers.retry.notified() => retrier.retry(),
                () = self.answers.forfeit.notified() => retrier.forfeit(),
                () = &mut forwarding => break,
            }
        }
        running.await.map(Some).map_err(|_| Failure {
            error: "The match broke down because of an internal error.".into(),
            loser: None,
        })
    }

    async fn pause(&mut self, error: String, loser: Option<Color>) -> Answer {
        let retried = self.answers.retry.notified();
        let forfeited = self.answers.forfeit.notified();
        (self.updates)(Update::Paused { error, loser });
        tokio::select! {
            biased;
            () = stopped(&mut self.stop) => Answer::Stop,
            () = retried => Answer::Retry,
            () = forfeited => Answer::Forfeit,
        }
    }
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|&stopped| stopped).await;
}

/// Replaces the file in one step, so that closing the app never leaves half of it.
pub(crate) fn write(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(&serde_json::to_vec(value)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temporary, path)
}

fn read_config(folder: &Path) -> Result<Config, String> {
    let bytes = std::fs::read(folder.join("tournament.json")).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn match_file(folder: &Path, n: usize) -> PathBuf {
    folder.join(format!("{n}.json"))
}

fn folder_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn locate(root: &Path, id: &str) -> Result<PathBuf, String> {
    if is_id(id) {
        Ok(root.join(id))
    } else {
        Err("This is not a tournament.".into())
    }
}

#[derive(Serialize)]
pub struct Listed {
    id: String,
    tournament: Result<Summary, String>,
}

#[derive(Serialize)]
struct Summary {
    variant: String,
    players: Vec<String>,
    played: usize,
    total: usize,
}

/// Counts match files without reading them; opening the tournament finds the damaged ones.
fn summary(folder: &Path) -> Result<Summary, String> {
    let config = read_config(folder)?;
    let variant = config.validate()?.name().to_owned();
    let total = schedule(config.players.len(), config.games_per_pair).len();
    Ok(Summary {
        variant,
        players: config
            .players
            .into_iter()
            .map(|player| player.name)
            .collect(),
        played: (1..=total)
            .filter(|&n| match_file(folder, n).exists())
            .count(),
        total,
    })
}

fn list(root: &Path) -> Result<Vec<Listed>, String> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut listed: Vec<Listed> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && is_id(&folder_name(path)))
        .map(|path| Listed {
            id: folder_name(&path),
            tournament: summary(&path),
        })
        .collect();
    listed.sort_by(|a, b| (b.id.len(), &b.id).cmp(&(a.id.len(), &a.id)));
    Ok(listed)
}

fn read_match(folder: &Path, n: usize) -> Result<MatchRecord, String> {
    let bytes = std::fs::read(match_file(folder, n)).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    let data = app.path().app_data_dir();
    Ok(data.map_err(|error| error.to_string())?.join("tournaments"))
}

/// Wakes the paused tournament; does nothing if none is paused.
#[derive(Clone, Default)]
pub struct Answers {
    retry: Arc<Notify>,
    forfeit: Arc<Notify>,
}

fn run(
    tournament: Tournament,
    activity: &Activity,
    answers: &Answers,
    updates: Channel<Update>,
) -> Result<(), String> {
    let (stopper, stop) = watch::channel(false);
    let run = Run {
        tournament,
        stop,
        answers: answers.clone(),
        updates: Arc::new(move |update| {
            let _ = updates.send(update);
        }),
    };
    activity.run(
        move || {
            stopper.send_replace(true);
        },
        run.play(),
    )
}

#[tauri::command]
pub async fn start_tournament(
    app: AppHandle,
    activity: State<'_, Activity>,
    answers: State<'_, Answers>,
    config: Config,
    updates: Channel<Update>,
) -> Result<(), String> {
    activity.check_idle()?;
    config.validate()?;
    let rules = rules(config.variant_json.as_deref())?;
    let (asks, _human_turns) = unbounded_channel();
    // A wrong path or a missing key cannot be corrected later, so every player starts once now.
    for player in &config.players {
        player.seat(&rules, &asks).await?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let folder = root(&app)?.join(now.as_millis().to_string());
    run(
        Tournament::create(folder, config)?,
        &activity,
        &answers,
        updates,
    )
}

#[tauri::command]
pub async fn continue_tournament(
    app: AppHandle,
    activity: State<'_, Activity>,
    answers: State<'_, Answers>,
    id: String,
    updates: Channel<Update>,
) -> Result<(), String> {
    activity.check_idle()?;
    let tournament = Tournament::load(locate(&root(&app)?, &id)?)?;
    run(tournament, &activity, &answers, updates)
}

#[tauri::command]
pub fn retry_tournament(answers: State<'_, Answers>) {
    answers.retry.notify_waiters();
}

/// Ends the pause with a forfeit of the player that failed; the next match follows.
#[tauri::command]
pub fn forfeit_match(answers: State<'_, Answers>) {
    answers.forfeit.notify_waiters();
}

#[tauri::command]
pub async fn list_tournaments(app: AppHandle) -> Result<Vec<Listed>, String> {
    list(&root(&app)?)
}

#[tauri::command]
pub async fn open_tournament(app: AppHandle, id: String) -> Result<Report, String> {
    Ok(Tournament::load(locate(&root(&app)?, &id)?)?.report())
}

#[tauri::command]
pub async fn tournament_match(app: AppHandle, id: String, n: usize) -> Result<MatchRecord, String> {
    read_match(&locate(&root(&app)?, &id)?, n)
}

#[cfg(test)]
mod tests;
