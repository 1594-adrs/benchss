use benchss_arena::{ForfeitReason, MatchResult};
use serde_json::{Value, json};

use super::*;

fn seat(player: Value) -> Value {
    let limits = json!({ "tool_calls": 30, "simulations": 10, "turn_seconds": null });
    json!({ "player": player, "limits": limits })
}

fn config(white: Value, black: Value) -> MatchConfig {
    serde_json::from_value(json!({
        "variant_json": null, "white": seat(white), "black": seat(black)
    }))
    .unwrap()
}

fn llm(key_variable: Option<&str>) -> Value {
    json!({
        "kind": "llm", "protocol": "open_ai", "base_url": "http://localhost:1/v1", "model": "m",
        "key_variable": key_variable, "effort": null, "keep_history": true,
    })
}

#[tokio::test]
async fn players_are_built_from_their_configuration() {
    let (asks, _receiver) = unbounded_channel();
    let rules = rules(None).unwrap();
    let program = std::env::current_exe().unwrap();
    let claude =
        json!({ "kind": "claude_code", "path": program, "model": "haiku", "effort": null });
    let config = config(llm(None), claude);
    let (white, inputs) = config.white.seat(&rules, &asks, None).await.unwrap();
    assert_eq!(white.player.name(), "m");
    assert!(inputs.is_none());
    let (black, _) = config.black.seat(&rules, &asks, None).await.unwrap();
    assert_eq!(black.player.name(), "Claude Code (haiku)");
}

#[tokio::test]
async fn every_protocol_and_search_is_understood() {
    let (asks, _receiver) = unbounded_channel();
    let rules = rules(None).unwrap();
    for protocol in ["anthropic", "open_ai", "text"] {
        let mut player = llm(Some("CARGO_PKG_NAME"));
        player["protocol"] = json!(protocol);
        let config = config(player, json!({ "kind": "human" }));
        assert!(config.white.seat(&rules, &asks, None).await.is_ok());
    }
    let saved_before_the_path = json!({ "kind": "claude_code", "model": null, "effort": null });
    assert!(
        serde_json::from_value::<crate::config::SeatConfig>(seat(saved_before_the_path)).is_ok()
    );
    for search in ["milliseconds", "depth", "nodes"] {
        let engine = json!({ "kind": "uci", "path": "x", "options": [], "search": { search: 5 } });
        assert!(serde_json::from_value::<crate::config::SeatConfig>(seat(engine)).is_ok());
    }
}

#[tokio::test]
async fn bad_configurations_explain_themselves() {
    let (asks, _receiver) = unbounded_channel();
    let rules = rules(None).unwrap();
    let claude =
        json!({ "kind": "claude_code", "path": "no-such-program", "model": null, "effort": null });
    let error = config(claude, json!({ "kind": "human" }))
        .white
        .seat(&rules, &asks, None)
        .await
        .err()
        .unwrap();
    assert!(error.starts_with("That Claude Code file cannot be used: "));
    let engine = json!({
        "kind": "uci", "path": "no-such-engine", "options": [["Hash", "16"]], "search": { "depth": 1 }
    });
    let config = config(llm(Some("gsk_a_key_shaped_like_a_name")), engine);
    let error = config.white.seat(&rules, &asks, None).await.err().unwrap();
    assert!(error.starts_with("The environment variable for the key is not set"));
    assert!(!error.contains("gsk_"), "{error}");
    let error = config.black.seat(&rules, &asks, None).await.err().unwrap();
    assert!(error.starts_with("cannot run the engine: "));
    for pasted in ["sk-ant-api03-secret", "a b", "", "1A", "Ñ", "A=B"] {
        let config = self::config(llm(Some(pasted)), json!({ "kind": "human" }));
        let error = config.white.seat(&rules, &asks, None).await.err().unwrap();
        assert!(error.starts_with("Write the name of the environment variable"));
        assert!(pasted.is_empty() || !error.contains(pasted), "{error}");
    }
    let mut remote = llm(Some("CARGO_PKG_NAME"));
    remote["base_url"] = json!("http://api.example.com/v1");
    let config = self::config(remote, json!({ "kind": "human" }));
    let error = config.white.seat(&rules, &asks, None).await.err().unwrap();
    assert!(error.contains("must start with https://"), "{error}");
    assert!(check_variant(Some("{}".into()), false).is_err());
}

#[test]
fn the_long_texts_of_an_old_record_still_load() {
    let json = json!({
        "name": "old", "start_fen": "a3k3/8/8/8/8/8/8/4K3 w - - 0 1",
        "pieces": [{ "letter": "a", "name": "Archer", "betza": "W", "description": "x".repeat(301) }],
    })
    .to_string();
    assert!(check_variant(Some(json.clone()), false).is_err());
    assert_eq!(check_variant(Some(json), true).unwrap().pieces.len(), 1);
}

#[tokio::test]
async fn a_human_turn_never_overtakes_its_events() {
    for _ in 0..64 {
        let (event_sender, events) = tokio::sync::broadcast::channel(4);
        let (ask_sender, asks) = unbounded_channel();
        let (sender, mut receiver) = unbounded_channel();
        let sink: Sink = Box::new(move |message| sender.send(message).unwrap());
        let color = Color::White;
        let event = Event::TurnStarted { color, ply: 0 };
        let ask = Message::YourTurn {
            color,
            legal: Vec::new(),
        };
        event_sender.send(event.clone()).unwrap();
        ask_sender.send(ask.clone()).unwrap();
        let running = tokio::spawn(async move { forward(events, asks, &sink).await });
        assert_eq!(receiver.recv().await, Some(Message::Event { event }));
        assert_eq!(receiver.recv().await, Some(ask));
        drop(event_sender);
        running.await.unwrap();
    }
}

#[tokio::test]
async fn humans_play_correct_mistakes_and_resign() {
    let (asks, human_turns) = unbounded_channel();
    let (sender, mut receiver) = unbounded_channel();
    let sink: Sink = Box::new(move |message| sender.send(message).unwrap());
    let rules = rules(None).unwrap();
    let human = json!({ "kind": "human" });
    let mut config = json!({
        "variant_json": null, "white": seat(human.clone()), "black": seat(human)
    });
    config["white"]["name"] = json!("Ada");
    config["black"]["name"] = json!(" ");
    let config: MatchConfig = serde_json::from_value(config).unwrap();
    let seats = json!({ "white": &config.white, "black": &config.black });
    let (white, white_inputs) = config.white.seat(&rules, &asks, None).await.unwrap();
    let (black, black_inputs) = config.black.seat(&rules, &asks, None).await.unwrap();
    assert_eq!([white.player.name(), black.player.name()], ["Ada", "Human"]);
    let game = Match::new(rules.start(), white, black);
    let folder = std::env::temp_dir().join(format!("benchss-app-{}", std::process::id()));
    let running = tokio::spawn(run(game, folder.clone(), seats.clone(), human_turns, sink));

    let mut asked = 0;
    let mut last_event = None;
    let path = loop {
        match receiver.recv().await.unwrap() {
            Message::YourTurn { color, legal } => {
                assert_eq!(legal.len(), 20);
                let ply = u32::from(color == Color::Black);
                assert_eq!(last_event, Some(Event::TurnStarted { color, ply }));
                asked += 1;
                let input = match asked {
                    1 => HumanInput::Move("e2e5".into()),
                    2 => HumanInput::Move("e2e4".into()),
                    _ => HumanInput::Resign,
                };
                let inputs = match color {
                    Color::White => &white_inputs,
                    Color::Black => &black_inputs,
                };
                inputs.as_ref().unwrap().send(input).ok().unwrap();
            }
            Message::Saved { path } => break path,
            Message::Event { event } => last_event = Some(event),
            Message::Unsaved { message } | Message::Failed { message } => panic!("{message}"),
            Message::TurnTaken { .. } => {}
        }
    };
    running.await.unwrap();
    assert_eq!(asked, 3);
    let bytes = std::fs::read(&path).unwrap();
    let record: MatchRecord = serde_json::from_slice(&bytes).unwrap();
    let saved: SavedMatch = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved.seats, Some(seats));
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(
        record.result(),
        Some(&MatchResult::Forfeit {
            loser: Color::Black,
            reason: ForfeitReason::PlayerError("resigned".into()),
        })
    );
}

#[tokio::test]
async fn a_stopped_match_goes_on_in_a_new_file() {
    let folder = std::env::temp_dir().join(format!("benchss-resume-{}", std::process::id()));
    let rules = rules(None).unwrap();
    let mut files: Vec<PathBuf> = Vec::new();
    for moves in [&["f2f3", "e7e5"][..], &["g2g4", "d8h4"]] {
        let (asks, human_turns) = unbounded_channel();
        let (sender, mut receiver) = unbounded_channel();
        let sink: Sink = Box::new(move |message| sender.send(message).unwrap());
        let human = json!({ "kind": "human" });
        let config = config(human.clone(), human);
        let (white, white_inputs) = config.white.seat(&rules, &asks, None).await.unwrap();
        let (black, black_inputs) = config.black.seat(&rules, &asks, None).await.unwrap();
        let game = match files.first() {
            Some(path) => {
                let file = path.file_name().unwrap().to_str().unwrap();
                let record = library::unfinished(&folder, file).unwrap();
                Match::resume(record, white, black).unwrap()
            }
            None => Match::new(rules.start(), white, black),
        };
        let stopper = game.stopper();
        let running = tokio::spawn(run(game, folder.clone(), Value::Null, human_turns, sink));
        let mut moves = moves.iter();
        files.push(loop {
            match receiver.recv().await.unwrap() {
                Message::YourTurn { color, .. } => match moves.next() {
                    Some(mv) => {
                        let inputs = match color {
                            Color::White => &white_inputs,
                            Color::Black => &black_inputs,
                        };
                        let input = HumanInput::Move((*mv).to_owned());
                        inputs.as_ref().unwrap().send(input).ok().unwrap();
                    }
                    None => stopper.stop(),
                },
                Message::Saved { path } => break path,
                Message::Event { .. } => {}
                Message::Unsaved { message } | Message::Failed { message } => panic!("{message}"),
                Message::TurnTaken { .. } => {}
            }
        });
        running.await.unwrap();
    }
    let read = |path: &PathBuf| -> MatchRecord {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    };
    let (first, second) = (read(&files[0]), read(&files[1]));
    std::fs::remove_dir_all(folder).unwrap();
    assert_ne!(files[0], files[1]);
    assert_eq!(first.result(), Some(&MatchResult::Stopped));
    assert_eq!(first.game().unwrap().moves().len(), 2);
    assert_eq!(second.game().unwrap().moves().len(), 4);
    assert_eq!(second.result().unwrap().winner(), Some(Color::Black));
}

/// Two humans who play `moves` and then wait.
async fn waiting_match(
    record: Option<MatchRecord>,
    moves: &[&str],
    folder: &Path,
) -> UnboundedReceiver<Message> {
    let (asks, human_turns) = unbounded_channel();
    let (sender, receiver) = unbounded_channel();
    let rules = rules(None).unwrap();
    let human = json!({ "kind": "human" });
    let config = config(human.clone(), human);
    let (white, white_inputs) = config.white.seat(&rules, &asks, None).await.unwrap();
    let (black, black_inputs) = config.black.seat(&rules, &asks, None).await.unwrap();
    let game = match record {
        Some(record) => Match::resume(record, white, black).unwrap(),
        None => Match::new(rules.start(), white, black),
    };
    let moves: Vec<String> = moves.iter().map(|&mv| mv.to_owned()).collect();
    let moves = Mutex::new(moves.into_iter());
    let inputs = [white_inputs.unwrap(), black_inputs.unwrap()];
    let sink: Sink = Box::new(move |message| {
        if let Message::YourTurn { color, .. } = &message
            && let Some(mv) = moves.lock().unwrap().next()
        {
            let _ = inputs[usize::from(*color == Color::Black)].send(HumanInput::Move(mv));
        }
        let _ = sender.send(message);
    });
    tokio::spawn(run(game, folder.to_owned(), Value::Null, human_turns, sink));
    receiver
}

const KILLED: &str = "BENCHSS_TEST_KILLED_MATCH";

#[tokio::test]
#[ignore = "a_killed_match_goes_on_from_its_last_move runs it as the process to kill"]
async fn a_match_until_it_is_killed() {
    let Ok(folder) = std::env::var(KILLED) else {
        return;
    };
    let _messages = waiting_match(None, &["f2f3", "e7e5"], Path::new(&folder)).await;
    std::future::pending().await
}

#[tokio::test]
async fn a_killed_match_goes_on_from_its_last_move() {
    let folder = std::env::temp_dir().join(format!("benchss-killed-{}", std::process::id()));
    let mut process = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "session::tests::a_match_until_it_is_killed",
            "--ignored",
        ])
        .env(KILLED, &folder)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let read = |path: &Path| -> Option<MatchRecord> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    };
    let saved = || {
        let entry = std::fs::read_dir(&folder).ok()?.next()?.ok()?;
        let record = read(&entry.path())?;
        (record.game().unwrap().moves().len() == 2).then_some((entry.path(), record))
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let (path, record) = loop {
        if let Some(saved) = saved() {
            break saved;
        }
        assert!(std::time::Instant::now() < deadline, "nothing was saved");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    process.kill().unwrap();
    process.wait().unwrap();
    assert_eq!(record.result(), None);

    let file = path.file_name().unwrap().to_str().unwrap();
    let unfinished = library::unfinished(&folder, file).unwrap();
    assert_eq!(unfinished, record);
    let mut messages = waiting_match(Some(unfinished), &["g2g4", "d8h4"], &folder).await;
    let finished = loop {
        match messages.recv().await.unwrap() {
            Message::Saved { path } => break path,
            Message::Unsaved { message } | Message::Failed { message } => panic!("{message}"),
            _ => {}
        }
    };
    assert_ne!(finished, path);
    assert_eq!(read(&path), Some(record));
    let finished = read(&finished).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(finished.game().unwrap().moves().len(), 4);
    assert_eq!(finished.result().unwrap().winner(), Some(Color::Black));
}

#[tokio::test]
async fn a_move_that_cannot_be_saved_is_told_once_and_then_saved() {
    let blocked = std::env::temp_dir().join(format!("benchss-blocked-{}", std::process::id()));
    std::fs::write(&blocked, "").unwrap();
    let (sender, mut messages) = unbounded_channel();
    let sink: Sink = Box::new(move |message| sender.send(message).unwrap());
    let empty = MatchRecord { events: Vec::new() };
    let (records, receiver) = watch::channel(empty.clone());
    let path = blocked.join("1.json");
    let saving = tokio::spawn(save_moves(
        receiver,
        path.clone(),
        Value::Null,
        Arc::new(sink),
    ));
    let mut unsaved = 0;
    for _ in 0..3 {
        records.send_replace(empty.clone());
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        while let Ok(message) = messages.try_recv() {
            assert!(matches!(message, Message::Unsaved { .. }), "{message:?}");
            unsaved += 1;
        }
    }
    assert_eq!(unsaved, 1);
    std::fs::remove_file(&blocked).unwrap();
    records.send_replace(empty);
    drop(records);
    saving.await.unwrap();
    assert_eq!(
        messages.recv().await,
        Some(Message::Saved { path: path.clone() })
    );
    assert!(path.exists());
    std::fs::remove_dir_all(blocked).unwrap();
}

#[test]
fn moves_are_written_for_people() {
    let rules = rules(None).unwrap();
    let moves = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let start = rules.start().to_fen();
    let written = notation(&rules.to_json(), &start, moves("f2f3 e7e5 g2g4 d8h4")).unwrap();
    let san: Vec<&str> = written.iter().map(|mv| mv.san.as_str()).collect();
    assert_eq!(san, ["f3", "e5", "g4", "Qh4#"]);
    assert!(written[3].check && !written[2].check);
    assert!(notation(&rules.to_json(), &start, moves("e2e5")).is_err());
}
