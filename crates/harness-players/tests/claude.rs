use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Duration, Instant};

use benchss_arena::{
    Event, ForfeitReason, Limits, Match, MatchRecord, MatchResult, Player, PlayerError, Seat, Turn,
    intro, tool_defs,
};
use benchss_harness_players::{ClaudeCodeConfig, ClaudeCodePlayer};
use benchss_rules::{Color, RuleSet};
use serde_json::{Value, json};

struct Quits;

impl Player for Quits {
    fn name(&self) -> &str {
        "quits"
    }

    fn take_turn<'a>(
        &'a mut self,
        _: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

fn fake(mode: &str) -> PathBuf {
    let extension = std::env::consts::EXE_EXTENSION;
    let test = std::env::current_exe().unwrap();
    let built = test
        .ancestors()
        .map(|folder| {
            folder
                .join("examples/fake_claude")
                .with_extension(extension)
        })
        .find(|path| path.exists())
        .unwrap();
    let copy = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(mode)
        .with_extension(extension);
    std::fs::copy(built, &copy).unwrap();
    copy
}

async fn play(path: PathBuf) -> MatchRecord {
    game(path).run().await
}

/// Whether the first thing to go wrong pauses the match.
async fn pauses(path: PathBuf) -> bool {
    let mut game = game(path);
    let (_retrier, stopper, mut events) = (game.retrier(), game.stopper(), game.events());
    tokio::spawn(game.run());
    while let Ok(event) = events.recv().await {
        if matches!(event, Event::Paused { .. }) {
            stopper.stop();
            return true;
        }
    }
    false
}

fn game(path: PathBuf) -> Match {
    let rules = RuleSet::standard();
    let config = ClaudeCodeConfig {
        path,
        model: Some("haiku".into()),
        effort: Some("low".into()),
    };
    let white = Seat {
        player: Box::new(ClaudeCodePlayer::new(config, rules.clone())),
        limits: Limits::default(),
    };
    let black = Seat {
        player: Box::new(Quits),
        limits: Limits::default(),
    };
    Match::new(rules.start(), white, black)
}

fn said(record: &MatchRecord) -> Vec<&str> {
    record
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Said { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn body(answer: &str) -> Value {
    serde_json::from_str(answer.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

fn lost(reason: ForfeitReason) -> Option<MatchResult> {
    Some(MatchResult::Forfeit {
        loser: Color::White,
        reason,
    })
}

#[tokio::test]
async fn plays_a_turn_and_dies_right_after_the_move() {
    let path = fake("plays");
    let started = Instant::now();
    let record = play(path.clone()).await;
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(record.result().unwrap().winner(), Some(Color::White));
    let deadline = Instant::now() + Duration::from_secs(2);
    while std::fs::remove_file(&path).is_err() {
        assert!(Instant::now() < deadline, "the process is still running");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let said = said(&record);
    assert!(said[0].starts_with("Game start. Your move.\n8 r n b q k b n r\n"));
    assert_eq!(
        said[1],
        intro(&RuleSet::standard(), Color::White, &Limits::default())
    );
    assert_eq!(said[2], "haiku low");
    let hello = body(said[3]);
    assert_eq!(hello["id"], 7);
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    let tools: Vec<Value> = tool_defs()
        .iter()
        .map(|t| json!({ "name": t.name, "description": t.description, "inputSchema": t.parameters }))
        .collect();
    assert_eq!(body(said[4])["result"], json!({ "tools": tools }));
    assert_eq!(
        body(said[5])["result"],
        json!({ "content": [{ "type": "text", "text": "e2e3 e2e4" }] })
    );
    let calls: Vec<(&str, &str)> = record
        .events
        .iter()
        .filter_map(|event| match event {
            Event::ToolCalled { name, result, .. } => Some((name.as_str(), result.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(calls, [("legal_moves", "e2e3 e2e4"), ("move", "ok")]);
}

#[tokio::test]
async fn words_that_arrive_after_their_move_are_kept() {
    let record = play(fake("lags")).await;
    assert_eq!(said(&record), ["Now the pawn."]);
    assert_eq!(record.result().unwrap().winner(), Some(Color::White));
}

#[tokio::test]
async fn its_retries_are_told() {
    let record = play(fake("retries")).await;
    assert!(record.events.contains(&Event::Retrying {
        color: Color::White,
        error: "429 rate limit".into(),
        ms: 512,
    }));
    assert_eq!(record.result().unwrap().winner(), Some(Color::White));
}

#[tokio::test]
async fn waits_for_its_service_do_not_spend_the_turn() {
    let record = play(fake("waits")).await;
    let spent = record.events.iter().find_map(|event| match event {
        Event::Moved { ms, .. } => *ms,
        _ => None,
    });
    assert!(spent.unwrap() < 2000, "{spent:?}");
}

#[test]
fn a_program_that_cannot_play_fails_the_check() {
    let check = |path: PathBuf| {
        let config = ClaudeCodeConfig {
            path,
            model: None,
            effort: None,
        };
        ClaudeCodePlayer::new(config, RuleSet::standard()).check()
    };
    assert!(check(fake("checks")).is_ok());
    assert!(check("no-such-program".into()).is_err());
    let script = check("claude.CMD".into()).unwrap_err();
    assert!(script.to_string().contains("choose claude.exe"));
}

#[tokio::test]
async fn turns_without_a_move_are_lost() {
    let record = play(fake("talks")).await;
    assert_eq!(said(&record), ["I resign."]);
    assert_eq!(record.result().cloned(), lost(ForfeitReason::NoMove));
    for (mode, message) in [
        ("fails", "Claude Code failed: Not logged in"),
        ("crashes", "Claude Code failed: unknown option"),
    ] {
        assert_eq!(
            play(fake(mode)).await.result().cloned(),
            lost(ForfeitReason::PlayerError(message.into()))
        );
    }
    let Some(MatchResult::Forfeit {
        reason: ForfeitReason::PlayerError(message),
        ..
    }) = play("no-such-program".into()).await.result().cloned()
    else {
        panic!("no error");
    };
    assert!(message.starts_with("cannot run Claude Code: "));
}

#[tokio::test]
async fn endless_output_is_cut_off() {
    let started = Instant::now();
    let record = play(fake("floods")).await;
    let message = "Claude Code failed: a line of its output is over 16 MB";
    assert_eq!(
        record.result().cloned(),
        lost(ForfeitReason::PlayerError(message.into()))
    );
    let record = play(fake("complains")).await;
    assert_eq!(record.result().unwrap().winner(), Some(Color::White));
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[tokio::test]
async fn only_technical_failures_pause() {
    for mode in ["fails", "crashes", "floods"] {
        assert!(pauses(fake(&format!("{mode}-pause"))).await, "{mode}");
    }
    assert!(pauses("no-such-program".into()).await);
    assert!(!pauses(fake("talks-pause")).await);
}

#[tokio::test]
async fn the_server_rejects_strangers() {
    let record = play(fake("probes")).await;
    let said = said(&record);
    assert_eq!(
        said[..3],
        [
            "HTTP/1.1 401 Unauthorized",
            "HTTP/1.1 405 Method Not Allowed",
            "HTTP/1.1 202 Accepted",
        ]
    );
    assert_eq!(body(said[3])["error"]["code"], -32601);
    assert_eq!(record.result().cloned(), lost(ForfeitReason::NoMove));
}
