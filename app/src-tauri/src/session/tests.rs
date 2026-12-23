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
    let claude = json!({ "kind": "claude_code", "model": "haiku", "effort": null });
    let config = config(llm(None), claude);
    let (white, inputs) = config.white.seat(&rules, &asks).await.unwrap();
    assert_eq!(white.player.name(), "m");
    assert!(inputs.is_none());
    let (black, _) = config.black.seat(&rules, &asks).await.unwrap();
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
        assert!(config.white.seat(&rules, &asks).await.is_ok());
    }
    for search in ["milliseconds", "depth", "nodes"] {
        let engine = json!({ "kind": "uci", "path": "x", "options": [], "search": { search: 5 } });
        assert!(serde_json::from_value::<crate::config::SeatConfig>(seat(engine)).is_ok());
    }
}

#[tokio::test]
async fn bad_configurations_explain_themselves() {
    let (asks, _receiver) = unbounded_channel();
    let rules = rules(None).unwrap();
    let engine = json!({
        "kind": "uci", "path": "no-such-engine", "options": [["Hash", "16"]], "search": { "depth": 1 }
    });
    let config = config(llm(Some("BENCHSS_NO_SUCH_KEY")), engine);
    let error = config.white.seat(&rules, &asks).await.err().unwrap();
    assert!(error.contains("BENCHSS_NO_SUCH_KEY is not set"));
    let error = config.black.seat(&rules, &asks).await.err().unwrap();
    assert!(error.starts_with("cannot run the engine: "));
    assert!(check_variant(Some("{}".into())).is_err());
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
    let config = config(human.clone(), human);
    let (white, white_inputs) = config.white.seat(&rules, &asks).await.unwrap();
    let (black, black_inputs) = config.black.seat(&rules, &asks).await.unwrap();
    let game = Match::new(rules.start(), white, black);
    let folder = std::env::temp_dir().join(format!("benchss-app-{}", std::process::id()));
    let running = tokio::spawn(run(game, folder.clone(), human_turns, sink));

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
            Message::Failed { message } => panic!("{message}"),
        }
    };
    running.await.unwrap();
    assert_eq!(asked, 3);
    let record: MatchRecord = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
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
        let (white, white_inputs) = config.white.seat(&rules, &asks).await.unwrap();
        let (black, black_inputs) = config.black.seat(&rules, &asks).await.unwrap();
        let game = match files.first() {
            Some(path) => {
                let file = path.file_name().unwrap().to_str().unwrap();
                let record = library::stopped(&folder, file).unwrap();
                Match::resume(record, white, black).unwrap()
            }
            None => Match::new(rules.start(), white, black),
        };
        let stopper = game.stopper();
        let running = tokio::spawn(run(game, folder.clone(), human_turns, sink));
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
                Message::Failed { message } => panic!("{message}"),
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
