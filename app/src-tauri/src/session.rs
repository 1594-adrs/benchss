use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use benchss_arena::{Event, Match, MatchRecord, Retrier, Seat};
use benchss_rules::{Color, Position, RuleSet};
use serde::Serialize;
use serde_json::{Value, json};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use crate::activity::Activity;
use crate::config::{MatchConfig, SeatConfig, rules};
use crate::external;
use crate::human::HumanInput;
use crate::library::{self, SavedMatch};
use crate::tournament::write;

const STANDARD_LETTERS: &str = "kqrbnp";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Event {
        event: Event,
    },
    YourTurn {
        color: Color,
        legal: Vec<String>,
    },
    /// An external agent has received its turn, so its clock starts.
    TurnTaken {
        color: Color,
    },
    Saved {
        path: PathBuf,
    },
    /// The last move could not be saved, but the match goes on.
    Unsaved {
        message: String,
    },
    Failed {
        message: String,
    },
}

pub(crate) type Sink = Box<dyn Fn(Message) + Send + Sync>;

type Inputs = [Option<UnboundedSender<HumanInput>>; 2];

/// Where the moves of the humans in the current match go, White first.
#[derive(Default)]
pub struct Humans(Mutex<Inputs>);

impl Humans {
    fn lock(&self) -> MutexGuard<'_, Inputs> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, color: Color, input: HumanInput) {
        if let Some(inputs) = &self.lock()[usize::from(color == Color::Black)] {
            let _ = inputs.send(input);
        }
    }
}

/// Retries the turn that paused the current match. Without it, a pause would end in a forfeit.
#[derive(Default)]
pub struct Pause(Mutex<Option<Retrier>>);

impl Pause {
    fn lock(&self) -> MutexGuard<'_, Option<Retrier>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Serialize)]
pub struct Variant {
    name: String,
    fen: String,
    pieces: Vec<ExtraPiece>,
}

#[derive(Serialize)]
struct ExtraPiece {
    letter: char,
    name: String,
    betza: String,
    about: String,
}

/// A move for people to read.
#[derive(Debug, PartialEq, Serialize)]
pub struct Notation {
    san: String,
    /// Whether it gives check.
    check: bool,
}

/// Describes a variant; one from a saved match may have longer texts than a new one.
#[tauri::command]
pub fn check_variant(json: Option<String>, saved: bool) -> Result<Variant, String> {
    let rules = match json {
        Some(json) if saved => {
            RuleSet::from_saved_json(&json).map_err(|error| error.to_string())?
        }
        json => rules(json.as_deref())?,
    };
    Ok(describe(&rules))
}

pub(crate) fn describe(rules: &Arc<RuleSet>) -> Variant {
    let pieces = rules
        .pieces()
        .iter()
        .filter(|piece| !STANDARD_LETTERS.contains(piece.letter.to_char()))
        .map(|piece| ExtraPiece {
            letter: piece.letter.to_char(),
            name: piece.name.clone(),
            betza: piece.betza.clone(),
            about: match &piece.description {
                Some(description) => description.clone(),
                None => format!("Betza {}", piece.betza),
            },
        })
        .collect();
    Variant {
        name: rules.name().to_owned(),
        fen: rules.start().to_fen(),
        pieces,
    }
}

/// Writes the moves played from `fen` in algebraic notation.
#[tauri::command]
pub fn notation(
    variant_json: &str,
    fen: &str,
    moves: Vec<String>,
) -> Result<Vec<Notation>, String> {
    let rules = RuleSet::from_saved_json(variant_json).map_err(|error| error.to_string())?;
    let mut position = Position::from_fen(&rules, fen).map_err(|error| error.to_string())?;
    let mut written = Vec::with_capacity(moves.len());
    for mv in moves {
        let mv = mv.parse().map_err(|error| format!("{mv}: {error}"))?;
        let san = position.san(mv).map_err(|error| error.to_string())?;
        position = position.play(mv).map_err(|error| error.to_string())?;
        written.push(Notation {
            san,
            check: position.is_check(),
        });
    }
    Ok(written)
}

#[tauri::command]
pub async fn start_match(
    app: AppHandle,
    config: MatchConfig,
    messages: Channel<Message>,
) -> Result<(), String> {
    let rules = rules(config.variant_json.as_deref())?;
    let start = |white, black| Ok(Match::new(rules.start(), white, black));
    launch(&app, &rules, [config.white, config.black], messages, start).await
}

/// Goes on with a match that did not finish; it is saved in a new file.
#[tauri::command]
pub async fn resume_match(
    app: AppHandle,
    file: String,
    white: SeatConfig,
    black: SeatConfig,
    messages: Channel<Message>,
) -> Result<(), String> {
    // The file of a running match is not complete yet, so this comes before reading it.
    app.state::<Activity>().check_idle()?;
    let record = library::unfinished(&library::folder(&app)?, &file)?;
    let game = record.game().map_err(|error| error.to_string())?;
    let resume =
        |white, black| Match::resume(record, white, black).map_err(|error| error.to_string());
    launch(
        &app,
        game.position().rules(),
        [white, black],
        messages,
        resume,
    )
    .await
}

async fn launch(
    app: &AppHandle,
    rules: &Arc<RuleSet>,
    [white, black]: [SeatConfig; 2],
    messages: Channel<Message>,
    build: impl FnOnce(Seat, Seat) -> Result<Match, String>,
) -> Result<(), String> {
    let activity = app.state::<Activity>();
    activity.check_idle()?;
    if white.is_external() && black.is_external() {
        return Err("Only one external agent can play in a match.".into());
    }
    let agent = if white.is_external() || black.is_external() {
        Some(external::server(app).await?)
    } else {
        None
    };
    let folder = library::folder(app)?;
    let told = agent.clone();
    let sink: Sink = Box::new(move |message| {
        if let (
            Some(agent),
            Message::Event {
                event: Event::Ended { result },
            },
        ) = (&told, &message)
        {
            agent.finish(result);
        }
        let _ = messages.send(message);
    });
    let (human_turns, asks) = unbounded_channel();
    let seats = json!({ "white": &white, "black": &black });
    let seat = async |name: &str, seat: SeatConfig| {
        let seat = seat.seat(rules, &human_turns, agent.as_ref()).await;
        seat.map_err(|error| format!("{name}: {error}"))
    };
    let (white_seat, white) = seat("White", white).await?;
    let (black_seat, black) = seat("Black", black).await?;
    let mut game = build(white_seat, black_seat)?;

    let stopper = game.stopper();
    let retrier = game.retrier();
    let humans = app.state::<Humans>();
    let mut inputs = humans.lock();
    activity.run(move || stopper.stop(), run(game, folder, seats, asks, sink))?;
    *inputs = [white, black];
    *app.state::<Pause>().lock() = Some(retrier);
    Ok(())
}

#[tauri::command]
pub fn play_move(humans: State<'_, Humans>, color: Color, mv: String) {
    humans.send(color, HumanInput::Move(mv));
}

#[tauri::command]
pub fn resign(humans: State<'_, Humans>, color: Color) {
    humans.send(color, HumanInput::Resign);
}

#[tauri::command]
pub fn retry_turn(pause: State<'_, Pause>) {
    if let Some(retrier) = pause.lock().as_ref() {
        retrier.retry();
    }
}

#[tauri::command]
pub fn stop_match(activity: State<'_, Activity>) {
    activity.stop();
}

/// Forwards a match to the window: first the events, then the human turn they led to.
pub(crate) async fn forward(
    mut events: Receiver<Event>,
    mut asks: UnboundedReceiver<Message>,
    sink: &Sink,
) {
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(event) => sink(Message::Event { event }),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            },
            Some(ask) = asks.recv() => {
                // The events that led to this turn were sent before it and must arrive first.
                loop {
                    match events.try_recv() {
                        Ok(event) => sink(Message::Event { event }),
                        Err(TryRecvError::Lagged(_)) => {}
                        Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                    }
                }
                sink(ask);
            }
        }
    }
}

async fn run(
    game: Match,
    folder: PathBuf,
    seats: Value,
    asks: UnboundedReceiver<Message>,
    sink: Sink,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let path = folder.join(format!("{}.json", now.as_millis()));
    let sink = Arc::new(sink);
    let events = game.events();
    let saving = tauri::async_runtime::spawn(save_moves(
        game.records(),
        path.clone(),
        seats.clone(),
        sink.clone(),
    ));
    let running = tauri::async_runtime::spawn(game.run());
    forward(events, asks, &sink).await;
    let ended = running.await;
    let _ = saving.await;
    let message = match ended {
        Ok(record) => match save(&path, record, &seats) {
            Ok(()) => Message::Saved { path },
            Err(error) => Message::Failed {
                message: format!("The match could not be saved: {error}"),
            },
        },
        Err(_) => Message::Failed {
            message:
                "The match broke down because of an internal error. Its moves are in Saved matches."
                    .into(),
        },
    };
    sink(message);
}

/// Saves the match after every move, so that a crash costs only the turn in progress.
async fn save_moves(
    mut records: watch::Receiver<MatchRecord>,
    path: PathBuf,
    seats: Value,
    sink: Arc<Sink>,
) {
    let mut failing = false;
    while records.changed().await.is_ok() {
        let record = records.borrow_and_update().clone();
        let saved = save(&path, record, &seats);
        let failed = saved.is_err();
        match saved {
            Ok(()) if failing => sink(Message::Saved { path: path.clone() }),
            Err(error) if !failing => sink(Message::Unsaved {
                message: format!("The last move could not be saved: {error}"),
            }),
            _ => {}
        }
        failing = failed;
    }
}

fn save(path: &Path, record: MatchRecord, seats: &Value) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let saved = SavedMatch {
        events: record.events,
        seats: Some(seats.clone()),
    };
    write(path, &saved)
}

#[cfg(test)]
mod tests;
