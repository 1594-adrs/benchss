use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use benchss_arena::{Event, ForfeitReason, Limits, Match, MatchRecord, MatchResult, Player, Seat};
use benchss_rules::{Color, RuleSet};
use benchss_uci_players::{Search, UciConfig, UciError, UciPlayer};

const VARIANT: &str = r#"{
  "name": "uci-test",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN" },
    { "letter": "c", "name": "Chancellor", "betza": "RN" }
  ],
  "start_fen": "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
  "promotion": ["q", "r", "b", "n", "a", "c"]
}"#;

fn fake(mode: &str) -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let built = test
        .ancestors()
        .map(|folder| {
            folder
                .join("examples/fake_engine")
                .with_extension(std::env::consts::EXE_EXTENSION)
        })
        .find(|path| path.exists())
        .unwrap();
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fake-{n}"));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir
        .join(mode)
        .with_extension(std::env::consts::EXE_EXTENSION);
    std::fs::copy(built, &copy).unwrap();
    // The folder outlives the run, and with it the mark that "dies-once" leaves.
    let _ = std::fs::remove_file(copy.with_extension("died"));
    copy
}

fn config(path: PathBuf) -> UciConfig {
    UciConfig {
        path,
        options: Vec::new(),
        search: Search::Depth(1),
    }
}

async fn start(mode: &str, rules: &Arc<RuleSet>) -> Result<UciPlayer, UciError> {
    UciPlayer::start(config(fake(mode)), rules).await
}

fn seat(player: UciPlayer) -> Seat {
    Seat {
        player: Box::new(player),
        limits: Limits::default(),
    }
}

async fn play(mode: &str) -> MatchRecord {
    let rules = RuleSet::standard();
    let white = seat(start(mode, &rules).await.unwrap());
    let black = seat(start(mode, &rules).await.unwrap());
    Match::new(rules.start(), white, black).run().await
}

fn real_engine() -> Option<PathBuf> {
    let Ok(path) = std::env::var("FAIRY_STOCKFISH") else {
        eprintln!("FAIRY_STOCKFISH is not set; skipping a test with the real engine");
        return None;
    };
    Some(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path)
            .canonicalize()
            .unwrap(),
    )
}

#[tokio::test]
async fn sends_the_whole_history_and_says_the_last_score() {
    let record = play("echo").await;
    let said: Vec<&str> = record
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Said { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let info = |moves: &str| {
        format!("info depth 2 score cp 2 string position fen {fen}{moves} | go depth 1")
    };
    assert_eq!(
        said,
        [
            info(""),
            info(" moves e2e4"),
            info(" moves e2e4 e7e5"),
            info(" moves e2e4 e7e5 g1f3"),
        ]
    );
}

#[tokio::test]
async fn bad_answers_forfeit() {
    for (mode, message) in [
        ("none", "the engine answered bestmove (none)"),
        ("garbage", "the engine answered bestmove hello"),
        (
            "illegal",
            "the engine answered bestmove e2e5: illegal move e2e5",
        ),
        ("dies", "the engine exited"),
        ("floods", "the engine sent a line over 64 KB"),
    ] {
        assert_eq!(
            play(mode).await.result(),
            Some(&MatchResult::Forfeit {
                loser: Color::White,
                reason: ForfeitReason::PlayerError(message.into()),
            }),
            "{mode}"
        );
    }
}

#[tokio::test]
async fn a_dead_engine_is_started_again_on_retry() {
    let rules = RuleSet::standard();
    let mut config = config(fake("dies-once"));
    config.options = vec![("Skill Level".into(), "3".into())];
    let white = seat(UciPlayer::start(config, &rules).await.unwrap());
    let black = seat(start("none", &rules).await.unwrap());
    let mut game = Match::new(rules.start(), white, black);
    let (retrier, mut events) = (game.retrier(), game.events());
    let running = tokio::spawn(game.run());
    let mut pauses = Vec::new();
    while let Ok(event) = events.recv().await {
        if let Event::Paused { error, .. } = event {
            pauses.push(error);
            retrier.retry();
        }
    }
    assert_eq!(pauses, ["the engine exited"]);
    assert_eq!(running.await.unwrap().game().unwrap().moves().len(), 1);
}

#[tokio::test]
async fn start_errors() {
    let standard = RuleSet::standard();
    let variant = RuleSet::from_json(VARIANT).unwrap();
    let missing = UciPlayer::start(config("no-such-engine".into()), &standard).await;
    assert!(matches!(missing, Err(UciError::Spawn(_))));
    assert!(matches!(
        start("exits", &standard).await,
        Err(UciError::Exited)
    ));
    for mode in ["echo", "loads-nothing"] {
        assert!(matches!(
            start(mode, &variant).await,
            Err(UciError::VariantUnsupported)
        ));
    }
    for (name, value) in [
        ("Hash", "16"),
        ("Skill Level", "1\nquit"),
        ("Skill Level\nquit", "1"),
    ] {
        let mut config = config(fake("echo"));
        config.options = vec![(name.into(), value.into())];
        match UciPlayer::start(config, &standard).await {
            Err(UciError::InvalidOption(option)) => assert_eq!(option, name),
            other => panic!("{name:?}: {other:?}"),
        }
    }
    let mut config = config(fake("echo"));
    config.options = vec![("skill level".into(), "3".into())];
    let player = UciPlayer::start(config, &standard).await.unwrap();
    assert_eq!(player.name(), "Fake echo");
}

#[tokio::test]
async fn silent_engine_times_out() {
    let started = Instant::now();
    assert!(matches!(
        start("silent", &RuleSet::standard()).await,
        Err(UciError::HandshakeTimeout)
    ));
    assert!(started.elapsed() < Duration::from_secs(12));
}

#[tokio::test]
async fn stopping_the_match_kills_the_engine() {
    let rules = RuleSet::standard();
    let path = fake("thinks");
    let white = UciPlayer::start(config(path.clone()), &rules)
        .await
        .unwrap();
    let black = start("thinks", &rules).await.unwrap();
    let game = Match::new(rules.start(), seat(white), seat(black));
    let stopper = game.stopper();
    let running = tokio::spawn(game.run());
    tokio::time::sleep(Duration::from_millis(300)).await;
    stopper.stop();
    let record = running.await.unwrap();
    assert_eq!(record.result(), Some(&MatchResult::Stopped));
    let deadline = Instant::now() + Duration::from_secs(2);
    while std::fs::remove_file(&path).is_err() {
        assert!(Instant::now() < deadline, "the engine is still running");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn real_engine_finishes_games_by_rules() {
    let Some(path) = real_engine() else { return };
    let variants: [Arc<RuleSet>; 2] = [RuleSet::standard(), RuleSet::from_json(VARIANT).unwrap()];
    for rules in variants {
        let engine = async || {
            UciPlayer::start(config(path.clone()), &rules)
                .await
                .unwrap()
        };
        let (white, black) = (engine().await, engine().await);
        assert!(white.name().starts_with("Fairy-Stockfish"));
        let record = Match::new(rules.start(), seat(white), seat(black))
            .run()
            .await;
        assert!(
            matches!(record.result(), Some(MatchResult::Rules { .. })),
            "{}: {:?}",
            rules.name(),
            record.result()
        );
    }
    let prefix = format!("benchss-{}-", std::process::id());
    let left = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with(&prefix)
        })
        .count();
    assert_eq!(left, 0);
}
