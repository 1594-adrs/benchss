use std::collections::{HashSet, VecDeque};
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use benchss_arena::{
    Event, ForfeitReason, Limits, Match, MatchRecord, MatchResult, Player, PlayerError,
    RecordError, Retrier, Seat, Stopper, Turn, TurnError,
};
use benchss_rules::{Color, Position, RuleSet};
use serde_json::{Value, json};

type TurnFuture<'a> = Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>>;

enum Act {
    Call(&'static str, Value),
    Play(&'static str),
    Say(&'static str),
    Stop(Arc<OnceLock<Stopper>>),
    Wait,
    Sleep(u64),
    GiveBack(u64),
    Fail(&'static str),
    Break(&'static str),
}

struct Script {
    name: &'static str,
    turns: VecDeque<Vec<Act>>,
}

impl Player for Script {
    fn name(&self) -> &str {
        self.name
    }

    fn take_turn<'a>(&'a mut self, turn: &'a mut Turn<'_>) -> TurnFuture<'a> {
        let acts = self.turns.pop_front().expect("unexpected turn");
        Box::pin(async move {
            for act in acts {
                match act {
                    Act::Call(name, args) => {
                        turn.call(name, &args);
                    }
                    Act::Play(mv) => turn.play(mv.parse().unwrap()).unwrap(),
                    Act::Say(text) => turn.say(text),
                    Act::Stop(stopper) => stopper.get().unwrap().stop(),
                    Act::Wait => std::future::pending().await,
                    Act::Sleep(seconds) => {
                        tokio::time::sleep(Duration::from_secs(seconds)).await;
                    }
                    Act::GiveBack(seconds) => turn.give_back(Duration::from_secs(seconds)),
                    Act::Fail(message) => return Err(PlayerError::new(message)),
                    Act::Break(message) => return Err(PlayerError::technical(message)),
                }
            }
            Ok(())
        })
    }
}

const UNTIMED: Limits = Limits {
    simulations: 10,
    tool_calls: 30,
    turn_time: None,
};

fn seat(name: &'static str, limits: Limits, turns: Vec<Vec<Act>>) -> Seat {
    Seat {
        player: Box::new(Script {
            name,
            turns: turns.into(),
        }),
        limits,
    }
}

fn standard(white: Vec<Vec<Act>>, black: Vec<Vec<Act>>) -> Match {
    Match::new(
        RuleSet::standard().start(),
        seat("w", UNTIMED, white),
        seat("b", UNTIMED, black),
    )
}

fn call_move(mv: &str) -> Act {
    Act::Call("move", json!({ "move": mv }))
}

fn moved(record: &MatchRecord) -> Vec<&str> {
    record
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Moved { mv, .. } => Some(mv.as_str()),
            _ => None,
        })
        .collect()
}

fn forfeit(loser: Color, reason: ForfeitReason) -> MatchResult {
    MatchResult::Forfeit { loser, reason }
}

async fn first_turn(limits: Limits, acts: Vec<Act>) -> MatchRecord {
    let white = seat("w", limits, vec![acts]);
    let black = seat("b", UNTIMED, vec![vec![]]);
    Match::new(RuleSet::standard().start(), white, black)
        .run()
        .await
}

#[test]
fn run_future_is_send_and_static() {
    fn assert_send_static<T: Send + 'static>(_: &T) {}
    fn assert_send<T: Send>() {}
    assert_send_static(&standard(vec![], vec![]).run());
    assert_send::<Turn<'static>>();
}

#[tokio::test]
async fn scholars_mate_by_both_paths() {
    let paths: [fn(&'static str) -> Act; 2] = [call_move, Act::Play];
    for act in paths {
        let turns = |moves: &[&'static str]| moves.iter().map(|&mv| vec![act(mv)]).collect();
        let record = standard(
            turns(&["e2e4", "f1c4", "d1h5", "h5f7"]),
            turns(&["e7e5", "b8c6", "g8f6"]),
        )
        .run()
        .await;
        assert_eq!(
            moved(&record),
            ["e2e4", "e7e5", "f1c4", "b8c6", "d1h5", "g8f6", "h5f7"]
        );
        assert_eq!(
            record.result(),
            Some(&MatchResult::Rules {
                outcome: "checkmate".into(),
                winner: Some(Color::White),
            })
        );
    }
}

#[tokio::test(start_paused = true)]
async fn events_are_exact_and_reach_subscribers() {
    let game = standard(
        vec![
            vec![call_move("e2e5"), Act::Say("hmm"), call_move("e2e4")],
            vec![Act::Play("g1f3")],
        ],
        vec![vec![Act::Play("e7e5")], vec![]],
    );
    let mut receiver = game.events();
    let record = game.run().await;
    let called = |mv: &str, result: &str| Event::ToolCalled {
        color: Color::White,
        name: "move".into(),
        args: json!({ "move": mv }).to_string(),
        result: result.into(),
    };
    let moved = |color, mv: &str, fen: &str| Event::Moved {
        color,
        mv: mv.into(),
        fen: fen.into(),
        ms: Some(0),
    };
    let turn = |color, ply| Event::TurnStarted { color, ply };
    assert_eq!(
        record.events,
        [
            Event::Started {
                variant: RuleSet::standard().name().into(),
                variant_json: RuleSet::standard().to_json(),
                start_fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
                white: "w".into(),
                black: "b".into(),
            },
            turn(Color::White, 0),
            called("e2e5", "error: e2e5 is illegal. Call legal_moves."),
            Event::Said {
                color: Color::White,
                text: "hmm".into(),
            },
            called("e2e4", "ok"),
            moved(
                Color::White,
                "e2e4",
                "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
            ),
            turn(Color::Black, 1),
            moved(
                Color::Black,
                "e7e5",
                "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2"
            ),
            turn(Color::White, 2),
            moved(
                Color::White,
                "g1f3",
                "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2"
            ),
            turn(Color::Black, 3),
            Event::Ended {
                result: forfeit(Color::Black, ForfeitReason::NoMove),
            },
        ]
    );
    let mut received = Vec::new();
    while let Ok(event) = receiver.recv().await {
        received.push(event);
    }
    assert_eq!(received, record.events);
    let json = serde_json::to_string(&record).unwrap();
    assert_eq!(serde_json::from_str::<MatchRecord>(&json).unwrap(), record);
}

#[tokio::test]
async fn stop_wins_over_a_move_made_in_the_same_turn() {
    let stopper = Arc::new(OnceLock::new());
    let game = standard(
        vec![vec![Act::Play("e2e4"), Act::Stop(stopper.clone())]],
        vec![],
    );
    stopper.set(game.stopper()).unwrap();
    let record = game.run().await;
    assert_eq!(moved(&record), ["e2e4"]);
    assert_eq!(record.result(), Some(&MatchResult::Stopped));
}

#[tokio::test]
async fn stop_wins_over_any_forfeit() {
    for last in [Act::Say("done"), Act::Fail("late")] {
        let stopper = Arc::new(OnceLock::new());
        let game = standard(vec![vec![Act::Stop(stopper.clone()), last]], vec![]);
        stopper.set(game.stopper()).unwrap();
        assert_eq!(game.run().await.result(), Some(&MatchResult::Stopped));
    }
}

#[tokio::test(start_paused = true)]
async fn a_move_counts_even_if_the_player_keeps_waiting() {
    let record = first_turn(Limits::default(), vec![Act::Play("e2e4"), Act::Wait]).await;
    assert_eq!(moved(&record), ["e2e4"]);
    assert_eq!(
        record.result(),
        Some(&forfeit(Color::Black, ForfeitReason::NoMove))
    );
}

#[tokio::test]
async fn an_error_after_moving_is_only_said() {
    let record = first_turn(UNTIMED, vec![Act::Play("e2e4"), Act::Fail("late")]).await;
    assert_eq!(moved(&record), ["e2e4"]);
    assert!(record.events.contains(&Event::Said {
        color: Color::White,
        text: "late".into(),
    }));
    assert_eq!(
        record.result(),
        Some(&forfeit(Color::Black, ForfeitReason::NoMove))
    );
}

#[tokio::test(start_paused = true)]
async fn using_up_tool_calls_forfeits_even_with_a_later_error_or_timeout() {
    let limits = Limits {
        tool_calls: 2,
        ..Limits::default()
    };
    for last in [Act::Say("done"), Act::Fail("late"), Act::Wait] {
        let board = || Act::Call("board", Value::Null);
        let record = first_turn(limits, vec![board(), board(), call_move("e2e4"), last]).await;
        assert!(moved(&record).is_empty());
        assert_eq!(
            record.result(),
            Some(&forfeit(Color::White, ForfeitReason::ToolCalls))
        );
    }
}

#[tokio::test]
async fn the_last_tool_call_can_be_the_move() {
    let limits = Limits {
        tool_calls: 2,
        ..UNTIMED
    };
    let acts = vec![Act::Call("board", Value::Null), call_move("e2e4")];
    let record = first_turn(limits, acts).await;
    assert_eq!(moved(&record), ["e2e4"]);
    assert_eq!(record.result().unwrap().winner(), Some(Color::White));
}

#[tokio::test(start_paused = true)]
async fn turn_time_forfeits() {
    let real = Instant::now();
    let virtual_start = tokio::time::Instant::now();
    let record = first_turn(Limits::default(), vec![Act::Wait]).await;
    assert_eq!(
        record.result(),
        Some(&forfeit(Color::White, ForfeitReason::Timeout))
    );
    let waited = virtual_start.elapsed();
    assert!(waited >= Duration::from_secs(120) && waited < Duration::from_secs(121));
    assert!(real.elapsed() < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn time_given_back_is_not_spent() {
    let limits = Limits {
        turn_time: Some(Duration::from_secs(10)),
        ..Limits::default()
    };
    // A wait of 6 s for a busy server and a reply that takes 5 s.
    let acts = vec![
        Act::GiveBack(6),
        Act::Sleep(6),
        Act::Sleep(5),
        Act::Play("e2e4"),
    ];
    let record = first_turn(limits, acts).await;
    let ms = record.events.iter().find_map(|event| match event {
        Event::Moved { ms, .. } => *ms,
        _ => None,
    });
    assert_eq!(ms, Some(5000));

    let start = tokio::time::Instant::now();
    let record = first_turn(limits, vec![Act::GiveBack(6), Act::Wait]).await;
    let timeout = forfeit(Color::White, ForfeitReason::Timeout);
    assert_eq!(record.result(), Some(&timeout));
    assert_eq!(start.elapsed().as_secs(), 16);

    let endless = Limits {
        turn_time: Some(Duration::MAX),
        ..Limits::default()
    };
    let record = first_turn(endless, vec![Act::GiveBack(u64::MAX), Act::Play("e2e4")]).await;
    assert_eq!(moved(&record), ["e2e4"]);
}

#[tokio::test]
async fn a_player_error_forfeits_with_its_message() {
    let record = first_turn(UNTIMED, vec![Act::Fail("no network")]).await;
    assert_eq!(
        record.result(),
        Some(&forfeit(
            Color::White,
            ForfeitReason::PlayerError("no network".into())
        ))
    );
}

/// Plays a match and answers each pause with `on_pause`.
async fn play_with_pauses(mut game: Match, on_pause: fn(&Retrier, &Stopper)) -> MatchRecord {
    let (retrier, stopper) = (game.retrier(), game.stopper());
    retrier.retry();
    let mut events = game.events();
    let running = tokio::spawn(game.run());
    while let Ok(event) = events.recv().await {
        if matches!(event, Event::Paused { .. }) {
            on_pause(&retrier, &stopper);
        }
    }
    running.await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_technical_error_pauses_until_a_retry() {
    let limits = Limits {
        simulations: 0,
        tool_calls: 2,
        turn_time: Some(Duration::from_secs(1)),
    };
    let board = || Act::Call("board", json!({}));
    let turns = vec![
        vec![board(), Act::Break("down")],
        vec![board(), Act::Break("still down")],
        vec![board(), call_move("e2e4")],
    ];
    let game = Match::new(
        RuleSet::standard().start(),
        seat("w", limits, turns),
        seat("b", UNTIMED, vec![vec![Act::Fail("resigned")]]),
    );
    let record = play_with_pauses(game, |retrier, _| {
        let retrier = retrier.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            retrier.retry();
        });
    })
    .await;
    let kept: Vec<&Event> = record
        .events
        .iter()
        .filter(|event| !matches!(event, Event::ToolCalled { .. } | Event::Started { .. }))
        .collect();
    let turn = |color, ply| Event::TurnStarted { color, ply };
    let paused = |error: &str| Event::Paused {
        color: Color::White,
        error: error.into(),
    };
    assert_eq!(
        kept,
        [
            &turn(Color::White, 0),
            &paused("down"),
            &turn(Color::White, 0),
            &paused("still down"),
            &turn(Color::White, 0),
            &Event::Moved {
                color: Color::White,
                mv: "e2e4".into(),
                fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".into(),
                ms: Some(0),
            },
            &turn(Color::Black, 1),
            &Event::Ended {
                result: forfeit(Color::Black, ForfeitReason::PlayerError("resigned".into())),
            },
        ]
    );
}

#[tokio::test]
async fn a_pause_ends_by_stopping_or_without_retriers() {
    let broken = || standard(vec![vec![Act::Break("down")]], vec![]);
    let record = play_with_pauses(broken(), |_, stopper| stopper.stop()).await;
    assert_eq!(record.result(), Some(&MatchResult::Stopped));

    let lost = forfeit(Color::White, ForfeitReason::PlayerError("down".into()));
    let mut game = broken();
    drop(game.retrier());
    assert_eq!(game.run().await.result(), Some(&lost));

    let record = broken().run().await;
    assert_eq!(record.result(), Some(&lost));
    assert!(
        !record
            .events
            .iter()
            .any(|event| matches!(event, Event::Paused { .. }))
    );
}

#[tokio::test]
async fn a_pause_can_end_in_a_forfeit() {
    let game = || {
        standard(
            vec![vec![Act::Play("e2e4")], vec![Act::Play("g1f3")]],
            vec![vec![Act::Play("e7e5")], vec![Act::Break("down")]],
        )
    };
    let record = play_with_pauses(game(), |retrier, _| retrier.forfeit()).await;
    let lost = forfeit(Color::Black, ForfeitReason::PlayerError("down".into()));
    assert_eq!(record.result(), Some(&lost));
    assert!(matches!(
        record.events[record.events.len() - 2],
        Event::Paused { .. }
    ));

    let mut early = game();
    let (retrier, stopper) = (early.retrier(), early.stopper());
    // Given before the pause, so it must not end it.
    retrier.forfeit();
    let mut events = early.events();
    let running = tokio::spawn(early.run());
    while !matches!(events.recv().await.unwrap(), Event::Paused { .. }) {}
    tokio::task::yield_now().await;
    stopper.stop();
    assert_eq!(running.await.unwrap().result(), Some(&MatchResult::Stopped));
}

#[tokio::test]
async fn every_move_leaves_a_record_that_can_go_on() {
    let game = standard(
        vec![vec![Act::Play("f2f3")], vec![Act::Play("g2g4")]],
        vec![vec![Act::Play("e7e5")], vec![Act::Play("d8h4")]],
    );
    let mut records = game.records();
    let running = tokio::spawn(game.run());
    let mut plies = Vec::new();
    while records.changed().await.is_ok() {
        let record = records.borrow_and_update().clone();
        assert_eq!(record.result(), None);
        assert!(matches!(record.events.last(), Some(Event::Moved { .. })));
        plies.push(record.game().unwrap().moves().len());
        let seats = || seat("w", UNTIMED, vec![]);
        assert!(Match::resume(record, seats(), seats()).is_ok());
    }
    assert_eq!(plies.last(), Some(&4));
    assert_eq!(running.await.unwrap().game().unwrap().moves().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn what_the_player_does_wrong_never_pauses() {
    let limits = Limits {
        simulations: 0,
        tool_calls: 1,
        turn_time: Some(Duration::from_secs(1)),
    };
    for (acts, reason) in [
        (vec![], ForfeitReason::NoMove),
        (vec![Act::Wait], ForfeitReason::Timeout),
        (
            vec![Act::Call("board", json!({})), Act::Break("down")],
            ForfeitReason::ToolCalls,
        ),
        (
            vec![Act::Fail("refused")],
            ForfeitReason::PlayerError("refused".into()),
        ),
    ] {
        let white = seat("w", limits, vec![acts]);
        let game = Match::new(
            RuleSet::standard().start(),
            white,
            seat("b", UNTIMED, vec![]),
        );
        let record = play_with_pauses(game, |_, _| panic!("paused")).await;
        assert_eq!(record.result(), Some(&forfeit(Color::White, reason)));
    }
}

fn plays(moves: &[&'static str]) -> Vec<Vec<Act>> {
    moves.iter().map(|mv| vec![Act::Play(mv)]).collect()
}

async fn stopped_after(white: &[&'static str], black: &[&'static str]) -> MatchRecord {
    let stopper = Arc::new(OnceLock::new());
    let mut white = plays(white);
    white.push(vec![Act::Stop(stopper.clone()), Act::Wait]);
    let game = standard(white, plays(black));
    stopper.set(game.stopper()).unwrap();
    let json = serde_json::to_string(&game.run().await).unwrap();
    serde_json::from_str(&json).unwrap()
}

#[tokio::test]
async fn a_stopped_match_resumes_and_keeps_its_whole_record() {
    let old = stopped_after(&["e2e4", "f1c4"], &["e7e5", "b8c6"]).await;
    let game = Match::resume(
        old.clone(),
        seat("new white", UNTIMED, plays(&["d1h5", "h5f7"])),
        seat("new black", UNTIMED, plays(&["g8f6"])),
    )
    .unwrap();
    let mut events = game.events();
    let record = game.run().await;
    let resumed = Event::Resumed {
        white: "new white".into(),
        black: "new black".into(),
    };
    assert_eq!(events.recv().await.unwrap(), resumed);
    let kept = old.events.len() - 1;
    assert_eq!(record.events[..kept], old.events[..kept]);
    assert_eq!(record.events[kept], resumed);
    assert_eq!(
        record.events[kept + 1],
        Event::TurnStarted {
            color: Color::White,
            ply: 4,
        }
    );
    assert_eq!(record.result().unwrap().winner(), Some(Color::White));
    assert_eq!(record.game().unwrap().moves().len(), 7);
}

#[tokio::test]
async fn a_repetition_counts_the_moves_before_resuming() {
    let old = stopped_after(&["g1f3", "f3g1"], &["g8f6", "f6g8"]).await;
    let game = Match::resume(
        old,
        seat("w", UNTIMED, plays(&["g1f3", "f3g1"])),
        seat("b", UNTIMED, plays(&["g8f6", "f6g8"])),
    );
    let record = game.unwrap().run().await;
    let draw = MatchResult::Rules {
        outcome: "repetition".into(),
        winner: None,
    };
    assert_eq!(record.result(), Some(&draw));
}

#[test]
fn records_are_checked_before_resuming() {
    let base = RuleSet::standard();
    let record = |fen: &str, variant: &str, mv: &str, result: Value| -> MatchRecord {
        serde_json::from_value(json!({ "events": [
            { "Started": { "variant": "standard", "variant_json": variant, "start_fen": fen,
                "white": "w", "black": "b" } },
            { "Moved": { "color": "White", "mv": mv, "fen": "" } },
            { "Ended": { "result": result } },
        ] }))
        .unwrap()
    };
    let resume = |record| {
        Match::resume(
            record,
            seat("w", UNTIMED, vec![]),
            seat("b", UNTIMED, vec![]),
        )
    };
    let (fen, variant) = (base.start().to_fen(), base.to_json());
    let stopped = json!("Stopped");

    let old_version = record(&fen, &variant, "e2e4", stopped.clone());
    assert!(matches!(
        old_version.events[1],
        Event::Moved { ms: None, .. }
    ));
    assert!(resume(old_version).is_ok());
    let mut wordy: Value = serde_json::from_str(VARIANT).unwrap();
    wordy["pieces"][0]["description"] = json!("Moves\n".repeat(100));
    assert!(RuleSet::from_json(&wordy.to_string()).is_err());
    let start = wordy["start_fen"].as_str().unwrap();
    assert!(resume(record(start, &wordy.to_string(), "e2e4", stopped.clone())).is_ok());

    let lost = json!({ "Forfeit": { "loser": "White", "reason": "Timeout" } });
    let error = |record| resume(record).err().unwrap();
    assert!(matches!(
        error(record(&fen, &variant, "e2e4", lost)),
        RecordError::Finished
    ));
    assert!(matches!(
        error(record(&fen, &variant, "e2e5", stopped.clone())),
        RecordError::Move(_)
    ));
    assert!(matches!(
        error(record(&fen, &variant, "hello", stopped.clone())),
        RecordError::Move(_)
    ));
    assert!(matches!(
        error(record("8/8", &variant, "e2e4", stopped.clone())),
        RecordError::Fen(_)
    ));
    assert!(matches!(
        error(record(&fen, "{}", "e2e4", stopped)),
        RecordError::Variant(_)
    ));
    assert!(matches!(
        error(MatchRecord { events: vec![] }),
        RecordError::NoStart
    ));
}

#[tokio::test]
async fn returning_without_a_move_forfeits() {
    let record = first_turn(UNTIMED, vec![]).await;
    assert_eq!(
        record.result(),
        Some(&forfeit(Color::White, ForfeitReason::NoMove))
    );
    assert_eq!(record.result().unwrap().winner(), Some(Color::Black));
}

#[tokio::test]
async fn stop_ends_a_match_whose_player_waits_forever() {
    let game = standard(vec![vec![Act::Say("thinking"), Act::Wait]], vec![]);
    let stopper = game.stopper();
    let mut receiver = game.events();
    let running = tokio::spawn(game.run());
    while !matches!(receiver.recv().await.unwrap(), Event::Said { .. }) {}
    stopper.stop();
    let record = running.await.unwrap();
    assert_eq!(record.result(), Some(&MatchResult::Stopped));
    assert_eq!(record.events.len(), 4);
    stopper.stop();
}

#[tokio::test]
async fn stop_before_run_gives_no_turn() {
    let game = standard(vec![], vec![]);
    game.stopper().stop();
    let record = game.run().await;
    assert!(matches!(
        record.events.as_slice(),
        [
            Event::Started { .. },
            Event::Ended {
                result: MatchResult::Stopped
            }
        ]
    ));
}

#[tokio::test]
async fn a_finished_start_position_gives_no_turn() {
    let rules = RuleSet::standard();
    let start = Position::from_fen(&rules, "7k/5Q2/8/6K1/8/8/8/8 b - - 0 1").unwrap();
    let game = Match::new(
        start,
        seat("w", UNTIMED, vec![]),
        seat("b", UNTIMED, vec![]),
    );
    let record = game.run().await;
    assert_eq!(record.events.len(), 2);
    assert!(matches!(record.events[0], Event::Started { .. }));
    assert_eq!(
        record.result(),
        Some(&MatchResult::Rules {
            outcome: "stalemate".into(),
            winner: None,
        })
    );
}

#[tokio::test]
async fn each_player_has_its_own_limits() {
    let limits = |simulations| Limits {
        simulations,
        ..UNTIMED
    };
    let acts = |mv: &'static str, simulations: usize| {
        let mut acts: Vec<Act> = (0..simulations)
            .map(|_| Act::Call("simulate", json!({ "moves": mv })))
            .collect();
        acts.push(Act::Play(mv));
        acts
    };
    let record = Match::new(
        RuleSet::standard().start(),
        seat("w", limits(1), vec![acts("e2e4", 2), vec![]]),
        seat("b", limits(3), vec![acts("e7e5", 4)]),
    )
    .run()
    .await;
    let refused = |side: Color| -> Vec<bool> {
        record
            .events
            .iter()
            .filter_map(|event| match event {
                Event::ToolCalled { color, result, .. } if *color == side => {
                    Some(result == "error: no simulations left this turn. Call move.")
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(refused(Color::White), [false, true]);
    assert_eq!(refused(Color::Black), [false, false, false, true]);
}

const VARIANT: &str = r#"{
  "name": "random-match",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN" },
    { "letter": "c", "name": "Cannon", "betza": "mRcpR" },
    { "letter": "h", "name": "Horse", "betza": "nN" },
    { "letter": "g", "name": "Grasshopper", "betza": "gRgB" }
  ],
  "start_fen": "rhcgkabr/pppppppp/8/8/8/8/PPPPPPPP/RHCGKABR w KQkq - 0 1",
  "promotion": ["q", "a", "c", "h", "g"]
}"#;

struct RandomPlayer(u64);

impl RandomPlayer {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

impl Player for RandomPlayer {
    fn name(&self) -> &str {
        "random"
    }

    fn take_turn<'a>(&'a mut self, turn: &'a mut Turn<'_>) -> TurnFuture<'a> {
        Box::pin(async move {
            let moves = turn.game().position().legal_moves();
            for _ in 0..self.below(4) {
                let preview = moves[self.below(moves.len())].to_string();
                let (name, args) = match self.below(6) {
                    0 => ("board", Value::Null),
                    1 => ("legal_moves", json!({ "from": &preview[..2] })),
                    2 => ("simulate", json!({ "moves": preview })),
                    3 => ("simulate", json!({ "moves": "a1a1 ?" })),
                    4 => ("move", json!({ "move": "a1a1" })),
                    _ => ("resign", json!({})),
                };
                turn.call(name, &args);
            }
            let mv = moves[self.below(moves.len())];
            if self.below(2) == 0 {
                turn.call("move", &json!({ "move": mv.to_string() }));
            } else {
                turn.play(mv)
                    .map_err(|error: TurnError| PlayerError::new(error.to_string()))?;
            }
            Ok(())
        })
    }
}

async fn play_and_replay(rules: Arc<RuleSet>, seed: u64) -> String {
    let random = |seed| Seat {
        player: Box::new(RandomPlayer(seed)),
        limits: Limits::default(),
    };
    let game = Match::new(rules.start(), random(seed), random(seed ^ 0xD1B5_4A32));
    let json = serde_json::to_string(&game.run().await).unwrap();
    let record: MatchRecord = serde_json::from_str(&json).unwrap();
    let Some(MatchResult::Rules { outcome, .. }) = record.result() else {
        panic!("seed {seed}: {:?}", record.result());
    };
    let last_fen = record.events.iter().rev().find_map(|event| match event {
        Event::Moved { fen, .. } => Some(fen),
        _ => None,
    });
    let replay = record.game().unwrap();
    assert_eq!(Some(&replay.position().to_fen()), last_fen, "seed {seed}");
    outcome.clone()
}

#[tokio::test]
async fn random_matches_end_by_rules_and_replay() {
    let started = Instant::now();
    let mut outcomes = HashSet::new();
    for rules in [RuleSet::standard(), RuleSet::from_json(VARIANT).unwrap()] {
        for seed in 1..=100u64 {
            let seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            outcomes.insert(play_and_replay(rules.clone(), seed).await);
        }
    }
    eprintln!("200 matches in {:?}: {outcomes:?}", started.elapsed());
    assert_eq!(
        outcomes,
        [
            "checkmate",
            "stalemate",
            "insufficient material",
            "repetition",
            "fifty moves"
        ]
        .map(String::from)
        .into()
    );
    assert!(started.elapsed() < Duration::from_secs(60));
}
