use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use super::*;

#[test]
fn every_pair_plays_its_matches_with_balanced_colors() {
    for players in 2..=12 {
        for games in 1..=20 {
            let schedule = schedule(players, games);
            assert_eq!(schedule.len(), players * (players - 1) / 2 * games);
            for first in 0..players {
                for second in first + 1..players {
                    let count = |white, black| {
                        let wanted = Pairing { white, black };
                        schedule
                            .iter()
                            .filter(|&&pairing| pairing == wanted)
                            .count()
                    };
                    let (one, other) = (count(first, second), count(second, first));
                    assert_eq!(one + other, games);
                    assert!(one.abs_diff(other) <= 1);
                }
            }
        }
    }
}

#[test]
fn rounds_alternate_colors_and_come_one_after_another() {
    let pairs = |games| {
        let pairs = schedule(3, games).into_iter();
        pairs.map(|p| (p.white, p.black)).collect::<Vec<_>>()
    };
    assert_eq!(pairs(1), [(0, 1), (2, 0), (1, 2)]);
    assert_eq!(pairs(2), [(0, 1), (2, 0), (1, 2), (1, 0), (0, 2), (2, 1)]);
}

fn moved(color: Color, ms: Option<u64>) -> Event {
    Event::Moved {
        color,
        mv: "e2e4".into(),
        fen: String::new(),
        ms,
    }
}

fn called(color: Color, name: &str, result: &str) -> Event {
    Event::ToolCalled {
        color,
        name: name.into(),
        args: "{}".into(),
        result: result.into(),
    }
}

fn ended(mut events: Vec<Event>, result: MatchResult) -> Option<Score> {
    events.push(Event::Ended { result });
    Score::new(&MatchRecord { events })
}

fn won(winner: Color) -> MatchResult {
    MatchResult::Rules {
        outcome: "checkmate".into(),
        winner: Some(winner),
    }
}

fn drawn() -> MatchResult {
    MatchResult::Rules {
        outcome: "repetition".into(),
        winner: None,
    }
}

fn forfeit(loser: Color, reason: ForfeitReason) -> MatchResult {
    MatchResult::Forfeit { loser, reason }
}

#[test]
fn the_table_adds_up_wins_draws_forfeits_illegal_moves_and_times() {
    use Color::{Black, White};
    let engine_error = "the engine answered bestmove e2e5: illegal move e2e5";
    let scores = [
        // 0 beats 1, who tried two illegal moves; its other errors are not illegal moves.
        ended(
            vec![
                moved(White, Some(100)),
                called(Black, "move", "error: e7e4 is illegal. Call legal_moves."),
                called(Black, " Move", "error: \"x\" is not a move."),
                called(Black, "simulate", "error: step 1: e7e4 is illegal."),
                called(Black, "move", "ok"),
                moved(Black, Some(1000)),
                moved(White, Some(301)),
            ],
            won(White),
        ),
        // 2 and 0 draw; a record from an older version has no times.
        ended(vec![moved(White, None), moved(Black, None)], drawn()),
        // 1 loses to 2 by an illegal engine move.
        ended(
            Vec::new(),
            forfeit(White, ForfeitReason::PlayerError(engine_error.into())),
        ),
        // 1 beats 0 by forfeit that is not an illegal move.
        ended(Vec::new(), forfeit(Black, ForfeitReason::Timeout)),
        None,
        None,
    ];
    let row =
        |player, rank, points, [played, wins, draws, losses]: [u32; 4], illegal_moves, forfeits| {
            Row {
                player,
                rank,
                points,
                played,
                wins,
                draws,
                losses,
                illegal_moves,
                forfeits,
                average_ms: [Some(200), Some(1000), None][player],
            }
        };
    assert_eq!(
        table(3, &schedule(3, 2), &scores),
        [
            row(0, 1, 1.5, [3, 1, 1, 1], 0, 1),
            row(2, 1, 1.5, [2, 1, 1, 0], 0, 0),
            row(1, 3, 1.0, [3, 1, 0, 2], 3, 1),
        ]
    );
}

#[test]
fn wins_break_ties_on_points() {
    // 0 wins one and loses one; 1 and 2 draw their match and share the rest.
    let pairings = [(0, 1), (2, 0), (1, 2), (3, 1), (3, 2)];
    let pairings = pairings.map(|(white, black)| Pairing { white, black });
    let scores = [
        ended(Vec::new(), won(Color::White)),
        ended(Vec::new(), won(Color::White)),
        ended(Vec::new(), drawn()),
        ended(Vec::new(), drawn()),
        None,
    ];
    let table = table(4, &pairings, &scores);
    let ranks: Vec<_> = table.iter().map(|r| (r.player, r.rank, r.points)).collect();
    assert_eq!(ranks, [(2, 1, 1.5), (0, 2, 1.0), (1, 3, 1.0), (3, 4, 0.5)]);
}

#[test]
fn stopped_and_unfinished_records_have_no_score() {
    assert_eq!(ended(Vec::new(), MatchResult::Stopped), None);
    assert_eq!(Score::new(&MatchRecord { events: Vec::new() }), None);
    let empty = table(2, &schedule(2, 1), &[None]);
    assert_eq!(empty[1].rank, 1);
    assert_eq!(empty[1].played, 0);
}

fn player(name: &str, url: &str) -> serde_json::Value {
    json!({
        "name": name,
        "seat": {
            "player": {
                "kind": "llm", "protocol": "text", "base_url": url, "model": name,
                "key_variable": null, "effort": null, "keep_history": true,
            },
            "limits": { "tool_calls": 1, "simulations": 1, "turn_seconds": 30 },
        },
    })
}

fn config(names: &[&str], games_per_pair: usize, url: &str) -> Config {
    let players: Vec<_> = names.iter().map(|name| player(name, url)).collect();
    let config = json!({
        "variant_json": null, "players": players, "games_per_pair": games_per_pair
    });
    serde_json::from_value(config).unwrap()
}

#[test]
fn limits_and_names_are_checked() {
    let check = |names: &[&str], games| {
        let config = config(names, games, "http://localhost:1");
        config.validate().map(|_| ())
    };
    let many: Vec<String> = (0..13).map(|n| n.to_string()).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(check(&["a", "b"], 1), Ok(()));
    assert_eq!(check(&many[..12], 20), Ok(()));
    assert!(check(&["a"], 1).is_err());
    assert!(check(&many, 1).is_err());
    assert!(check(&["a", "b"], 0).is_err());
    assert!(check(&["a", "b"], 21).is_err());
    assert!(check(&["a", " "], 1).is_err());
    assert!(check(&["a", " a "], 1).is_err());
    for (kind, told) in [
        ("human", "b is human"),
        ("external", "b is an external agent"),
    ] {
        let mut human = config(&["a", "b"], 1, "http://localhost:1");
        let limits = json!({ "tool_calls": 1, "simulations": 1, "turn_seconds": null });
        let seat = json!({ "player": { "kind": kind }, "limits": limits });
        human.players[1].seat = serde_json::from_value(seat).unwrap();
        assert!(human.validate().err().unwrap().contains(told));
    }
}

#[test]
fn only_digits_name_a_tournament() {
    let root = Path::new("root");
    assert_eq!(locate(root, "17").unwrap(), root.join("17"));
    for id in [
        "", "..", "1/..", "1\\2", "C:", "C:\\1", "/1", "CON", "1.json", "-1", "١",
    ] {
        assert!(locate(root, id).is_err(), "{id}");
    }
}

/// A folder in the temporary directory, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("benchss-tournament-{}-{name}", std::process::id());
        Folder(std::env::temp_dir().join(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A model that never moves, so White forfeits every match at once; any status but 200 is an error.
/// It does not know the model `missing`.
fn server(status: u16) -> (String, Arc<AtomicU16>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let status = Arc::new(AtomicU16::new(status));
    let current = status.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let reply = r#"{"choices":[{"message":{"content":"board"}}]}"#;
            let status = match String::from_utf8(body).unwrap() {
                body if body.contains(r#""model":"missing""#) => 404,
                _ => current.load(Ordering::Relaxed),
            };
            let answer = format!(
                "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{reply}",
                reply.len()
            );
            stream.get_mut().write_all(answer.as_bytes()).unwrap();
        }
    });
    (url, status)
}

struct Running {
    updates: UnboundedReceiver<Update>,
    stop: watch::Sender<bool>,
    answers: Answers,
}

fn play(tournament: Tournament) -> Running {
    let (stop, stopped) = watch::channel(false);
    let (sender, updates) = unbounded_channel();
    let answers = Answers::default();
    let run = Run {
        tournament,
        stop: stopped,
        answers: answers.clone(),
        updates: Arc::new(move |update| drop(sender.send(update))),
    };
    tokio::spawn(run.play());
    Running {
        updates,
        stop,
        answers,
    }
}

impl Running {
    async fn next(&mut self) -> Option<Update> {
        let next = tokio::time::timeout(Duration::from_secs(30), self.updates.recv());
        next.await.unwrap()
    }

    /// Waits for a pause, inside a turn or between matches.
    async fn paused(&mut self) -> String {
        self.failed().await.0
    }

    /// The error of the next pause and the player that can forfeit.
    async fn failed(&mut self) -> (String, Option<Color>) {
        loop {
            match self.next().await.unwrap() {
                Update::Paused { error, loser } => return (error, loser),
                Update::Event {
                    event: Event::Paused { error, color },
                } => return (error, Some(color)),
                Update::Finished => panic!("finished without a pause"),
                _ => {}
            }
        }
    }

    /// The matches played until the end, in order.
    async fn finish(mut self) -> Vec<usize> {
        let mut played = Vec::new();
        while let Some(update) = self.next().await {
            match update {
                Update::Playing { n } => played.push(n),
                Update::Paused { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        played
    }
}

#[tokio::test]
async fn continuing_plays_only_what_is_missing_or_damaged() {
    let (url, _) = server(200);
    let folder = Folder::new("continue");
    let path = folder.0.join("17");
    let load = || Tournament::load(path.clone()).unwrap();
    let tournament = Tournament::create(path.clone(), config(&["a", "b", "c"], 2, &url)).unwrap();
    assert_eq!(play(tournament).finish().await, [1, 2, 3, 4, 5, 6]);
    let report = load().report();
    assert!(report.games.iter().all(|game| game.result.is_some()));
    assert_eq!(report.table.iter().map(|row| row.played).sum::<u32>(), 12);
    assert!(play(load()).finish().await.is_empty());

    std::fs::remove_file(match_file(&path, 6)).unwrap();
    assert!(load().damaged.is_empty());
    assert_eq!(play(load()).finish().await, [6]);

    std::fs::write(match_file(&path, 2), "{\"events\":[").unwrap();
    std::fs::write(match_file(&path, 4), "{\"events\":[]}").unwrap();
    assert_eq!(load().damaged, [2, 4]);
    assert_eq!(play(load()).finish().await, [2, 4]);
    assert!(load().damaged.is_empty());
}

#[tokio::test]
async fn a_failing_server_pauses_until_the_turn_is_retried() {
    let (url, status) = server(400);
    let folder = Folder::new("server");
    let path = folder.0.join("17");
    let tournament = Tournament::create(path.clone(), config(&["a", "b"], 2, &url)).unwrap();
    let mut running = play(tournament);
    assert!(running.paused().await.starts_with("400"));
    running.answers.retry.notify_waiters();
    assert!(running.paused().await.starts_with("400"));
    assert!(!match_file(&path, 1).exists());
    status.store(200, Ordering::Relaxed);
    running.answers.retry.notify_waiters();
    assert_eq!(running.finish().await, [2]);
    let table = Tournament::load(path).unwrap().report().table;
    assert_eq!(table.iter().map(|row| row.forfeits).sum::<u32>(), 2);
}

#[tokio::test]
async fn a_failing_player_forfeits_and_the_others_play_on() {
    let (url, _) = server(200);
    let folder = Folder::new("forfeit");
    let path = folder.0.join("17");
    let config = config(&["a", "missing", "c"], 2, &url);
    let mut running = play(Tournament::create(path.clone(), config).unwrap());
    // The model that does not exist plays White in matches 3 and 4.
    for _ in 0..2 {
        let (error, loser) = running.failed().await;
        assert!(error.starts_with("404 "), "{error}");
        assert_eq!(loser, Some(Color::White));
        running.answers.forfeit.notify_waiters();
    }
    assert_eq!(running.finish().await, [5, 6]);

    let report = Tournament::load(path.clone()).unwrap().report();
    assert!(report.games.iter().all(|game| game.result.is_some()));
    for n in [3, 4] {
        let record = read_match(&path, n).unwrap();
        assert!(record.game().is_ok());
        assert!(matches!(
            record.result(),
            Some(MatchResult::Forfeit { loser: Color::White, reason: ForfeitReason::PlayerError(error) })
                if error.starts_with("404 ")
        ));
    }
}

#[tokio::test]
async fn a_player_that_cannot_start_forfeits_and_the_others_play_on() {
    let (url, _) = server(200);
    let folder = Folder::new("absent");
    let path = folder.0.join("17");
    let mut tournament =
        Tournament::create(path.clone(), config(&["a", "b", "c"], 1, &url)).unwrap();
    tournament.config.players[1] = config(&["b", "x"], 1, "nowhere").players.remove(0);
    let mut running = play(tournament);
    for color in [Color::Black, Color::White] {
        let (error, loser) = running.failed().await;
        assert!(error.starts_with("b could not start: "), "{error}");
        assert_eq!(loser, Some(color));
        running.answers.forfeit.notify_waiters();
    }
    assert!(running.finish().await.is_empty());

    let report = Tournament::load(path.clone()).unwrap().report();
    let row = |player| {
        report
            .table
            .iter()
            .find(|row| row.player == player)
            .unwrap()
    };
    let absent = row(1);
    assert_eq!((absent.played, absent.losses, absent.forfeits), (2, 2, 2));
    assert_eq!(absent.average_ms, None);
    assert_eq!((row(0).wins, row(0).forfeits), (2, 0));
    let record = read_match(&path, 1).unwrap();
    assert!(record.game().unwrap().moves().is_empty());
    assert!(matches!(
        record.events.as_slice(),
        [Event::Started { white, black, .. }, Event::Paused { color: Color::Black, .. }, Event::Ended { .. }]
            if white == "a" && black == "b"
    ));
}

#[test]
fn a_tournament_from_the_first_version_still_opens() {
    let folder = Folder::new("old");
    let path = folder.0.join("17");
    std::fs::create_dir_all(&path).unwrap();
    let description = "Moves as a bishop or a knight.\\n".repeat(20);
    let variant = format!(
        r#"{{"name":"old","pieces":[{{"letter":"a","name":"Archbishop","betza":"BN","description":"{description}"}}],"promotion":["q","r","b","n"],"start_fen":"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBAKBNR w KQkq - 0 1"}}"#
    );
    assert!(rules(Some(&variant)).is_err());
    let variant = serde_json::to_string(&variant).unwrap();
    let seat = |variable: &str| {
        format!(
            r#"{{"player":{{"kind":"llm","protocol":"open_ai","base_url":"http://example.com/v1","model":"m","key_variable":"{variable}","effort":null,"keep_history":true}},"limits":{{"tool_calls":30,"simulations":10,"turn_seconds":120}}}}"#
        )
    };
    let config = format!(
        r#"{{"variant_json":{variant},"players":[{{"name":"a","seat":{}}},{{"name":"b","seat":{}}}],"games_per_pair":1}}"#,
        seat("OPENAI_API_KEY"),
        seat("not-a-name")
    );
    std::fs::write(path.join("tournament.json"), config).unwrap();
    let record = format!(
        r#"{{"events":[{{"Started":{{"variant":"old","variant_json":{variant},"start_fen":"","white":"m","black":"m"}}}},{{"TurnStarted":{{"color":"White","ply":0}}}},{{"Ended":{{"result":{{"Forfeit":{{"loser":"White","reason":"Timeout"}}}}}}}}]}}"#
    );
    std::fs::write(path.join("1.json"), record).unwrap();
    let report = Tournament::load(path).unwrap().report();
    assert!(report.damaged.is_empty());
    assert_eq!(report.table[0].wins, 1);
    let listed = list(&folder.0).unwrap();
    assert_eq!(listed[0].tournament.as_ref().unwrap().played, 1);
}

#[tokio::test]
async fn a_stopped_match_is_not_saved() {
    let (url, _) = server(400);
    let folder = Folder::new("stop");
    let path = folder.0.join("17");
    let tournament = Tournament::create(path.clone(), config(&["a", "b"], 1, &url)).unwrap();
    let mut running = play(tournament);
    running.paused().await;
    running.stop.send_replace(true);
    assert!(running.finish().await.is_empty());
    assert!(!match_file(&path, 1).exists());
    assert_eq!(Tournament::load(path).unwrap().scores, [None]);
}

#[tokio::test]
async fn a_player_that_cannot_start_pauses_and_is_started_again() {
    let (url, _) = server(200);
    let folder = Folder::new("start");
    let path = folder.0.join("17");
    let tournament = Tournament::create(path.clone(), config(&["a", "b"], 1, &url)).unwrap();
    let mut broken = tournament;
    broken.config.players = config(&["a", "b"], 1, "nowhere").players;
    let mut running = play(broken);
    for _ in 0..2 {
        let error = running.paused().await;
        assert!(error.starts_with("a could not start: "), "{error}");
        running.answers.retry.notify_waiters();
    }
    running.paused().await;
    running.stop.send_replace(true);
    assert!(running.finish().await.is_empty());
    assert_eq!(Tournament::load(path).unwrap().scores, [None]);
}

#[test]
fn a_damaged_tournament_does_not_break_the_list() {
    let folder = Folder::new("list");
    assert!(list(&folder.0).unwrap().is_empty());
    for id in ["9", "17"] {
        let config = config(&["a", "b"], 3, "http://localhost:1");
        Tournament::create(folder.0.join(id), config).unwrap();
    }
    std::fs::write(folder.0.join("17").join("2.json"), "{}").unwrap();
    std::fs::create_dir(folder.0.join("12")).unwrap();
    std::fs::create_dir(folder.0.join("other")).unwrap();
    let listed = list(&folder.0).unwrap();
    let ids: Vec<_> = listed.iter().map(|listed| listed.id.as_str()).collect();
    assert_eq!(ids, ["17", "12", "9"]);
    let summary = listed[0].tournament.as_ref().unwrap();
    assert_eq!((summary.played, summary.total), (1, 3));
    assert!(listed[1].tournament.is_err());
}
