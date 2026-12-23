use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use benchss_arena::{Event, Match, MatchRecord, Stopper};
use benchss_rules::Color;
use serde::Serialize;
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::config::{MatchConfig, rules};
use crate::human::HumanInput;

const STANDARD_LETTERS: &str = "kqrbnp";
const ALREADY_RUNNING: &str = "A match is already running.";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Event { event: Event },
    YourTurn { color: Color, legal: Vec<String> },
    Saved { path: PathBuf },
    Failed { message: String },
}

type Sink = Box<dyn Fn(Message) + Send + Sync>;

struct Session {
    stopper: Stopper,
    white: Option<UnboundedSender<HumanInput>>,
    black: Option<UnboundedSender<HumanInput>>,
    done: JoinHandle<()>,
}

#[derive(Default)]
pub struct Sessions(Mutex<Option<Session>>);

impl Sessions {
    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_running(&self) -> bool {
        let session = self.lock();
        session
            .as_ref()
            .is_some_and(|session| !session.done.inner().is_finished())
    }

    /// Stops the match and returns the task that ends once it is saved.
    pub fn stop(&self) -> Option<JoinHandle<()>> {
        let session = self.lock().take()?;
        session.stopper.stop();
        Some(session.done)
    }

    fn send(&self, color: Color, input: HumanInput) {
        if let Some(session) = self.lock().as_ref() {
            let inputs = match color {
                Color::White => &session.white,
                Color::Black => &session.black,
            };
            if let Some(inputs) = inputs {
                let _ = inputs.send(input);
            }
        }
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
    sessions: State<'_, Sessions>,
    config: MatchConfig,
    messages: Channel<Message>,
) -> Result<(), String> {
    if sessions.is_running() {
        return Err(ALREADY_RUNNING.to_owned());
    }
    let data = app.path().app_data_dir();
    let folder = data.map_err(|error| error.to_string())?.join("matches");
    let sink: Sink = Box::new(move |message| {
        let _ = messages.send(message);
    });
    let rules = rules(config.variant_json.as_deref())?;
    let (human_turns, asks) = unbounded_channel();
    let seat = async |name: &str, seat: crate::config::SeatConfig| {
        let seat = seat.seat(&rules, &human_turns).await;
        seat.map_err(|error| format!("{name}: {error}"))
    };
    let (white_seat, white) = seat("White", config.white).await?;
    let (black_seat, black) = seat("Black", config.black).await?;
    let game = Match::new(rules.start(), white_seat, black_seat);

    let mut session = sessions.lock();
    if session
        .as_ref()
        .is_some_and(|session| !session.done.inner().is_finished())
    {
        return Err(ALREADY_RUNNING.to_owned());
    }
    *session = Some(Session {
        stopper: game.stopper(),
        white,
        black,
        done: tauri::async_runtime::spawn(run(game, folder, asks, sink)),
    });
    Ok(())
}

#[tauri::command]
pub fn play_move(sessions: State<'_, Sessions>, color: Color, mv: String) {
    sessions.send(color, HumanInput::Move(mv));
}

#[tauri::command]
pub fn resign(sessions: State<'_, Sessions>, color: Color) {
    sessions.send(color, HumanInput::Resign);
}

#[tauri::command]
pub fn stop_match(sessions: State<'_, Sessions>) {
    if let Some(session) = sessions.lock().as_ref() {
        session.stopper.stop();
    }
}

/// Forwards a match to the window: first the events, then the human turn they led to.
async fn forward(mut events: Receiver<Event>, mut asks: UnboundedReceiver<Message>, sink: &Sink) {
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
