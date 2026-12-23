use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use benchss_arena::{Event, Match, MatchRecord, Retrier, Seat};
use benchss_rules::{Color, RuleSet};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::activity::Activity;
use crate::config::{MatchConfig, SeatConfig, rules};
use crate::human::HumanInput;
use crate::library;

const STANDARD_LETTERS: &str = "kqrbnp";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Event { event: Event },
    YourTurn { color: Color, legal: Vec<String> },
    Saved { path: PathBuf },
    Failed { message: String },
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
    about: String,
}

#[tauri::command]
pub fn check_variant(json: Option<String>) -> Result<Variant, String> {
    let rules = rules(json.as_deref())?;
    let pieces = rules
        .pieces()
        .iter()
        .filter(|piece| !STANDARD_LETTERS.contains(piece.letter.to_char()))
        .map(|piece| ExtraPiece {
            letter: piece.letter.to_char(),
            name: piece.name.clone(),
            about: match &piece.description {
                Some(description) => description.clone(),
                None => format!("Betza {}", piece.betza),
            },
        })
        .collect();
    Ok(Variant {
        name: rules.name().to_owned(),
        fen: rules.start().to_fen(),
        pieces,
    })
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

/// Goes on with a stopped match; the result is saved in a new file.
#[tauri::command]
pub async fn resume_match(
    app: AppHandle,
    file: String,
    white: SeatConfig,
    black: SeatConfig,
    messages: Channel<Message>,
) -> Result<(), String> {
    let record = library::stopped(&library::folder(&app)?, &file)?;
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
    let folder = library::folder(app)?;
    let sink: Sink = Box::new(move |message| {
        let _ = messages.send(message);
    });
    let (human_turns, asks) = unbounded_channel();
    let seat = async |name: &str, seat: SeatConfig| {
        let seat = seat.seat(rules, &human_turns).await;
        seat.map_err(|error| format!("{name}: {error}"))
    };
    let (white_seat, white) = seat("White", white).await?;
    let (black_seat, black) = seat("Black", black).await?;
    let mut game = build(white_seat, black_seat)?;

    let stopper = game.stopper();
    let retrier = game.retrier();
    let humans = app.state::<Humans>();
    let mut inputs = humans.lock();
    activity.run(move || stopper.stop(), run(game, folder, asks, sink))?;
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

async fn run(game: Match, folder: PathBuf, asks: UnboundedReceiver<Message>, sink: Sink) {
    let events = game.events();
    let running = tauri::async_runtime::spawn(game.run());
    forward(events, asks, &sink).await;
    let message = match running.await {
        Ok(record) => match save(&record, &folder) {
            Ok(path) => Message::Saved { path },
            Err(error) => Message::Failed {
                message: format!("The match could not be saved: {error}"),
            },
        },
        Err(_) => Message::Failed {
            message: "The match broke down because of an internal error. It was not saved.".into(),
        },
    };
    sink(message);
}

fn save(record: &MatchRecord, folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let path = folder.join(format!("{}.json", now.as_millis()));
    std::fs::write(&path, serde_json::to_vec(record)?)?;
    Ok(path)
}

#[cfg(test)]
mod tests;
