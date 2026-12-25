use benchss_arena::{Event, ForfeitReason, Limits, Match, MatchRecord, Seat};
use benchss_rules::RuleSet;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::*;

const TOKEN: &str = "secret";

/// Plays fixed moves and quits when they run out.
struct Script(Vec<&'static str>);

impl Player for Script {
    fn name(&self) -> &str {
        "script"
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        Box::pin(async {
            if !self.0.is_empty() {
                turn.play(self.0.remove(0).parse().unwrap()).unwrap();
            }
            Ok(())
        })
    }
}

async fn server(longest_wait: u64, patience: u64) -> ExternalServer {
    let ms = Duration::from_millis;
    ExternalServer::open(0, TOKEN.into(), ms(longest_wait), ms(patience))
        .await
        .unwrap()
}

fn game(server: &ExternalServer, limits: Limits, replies: &[&'static str]) -> Match {
    let white = Seat {
        player: Box::new(server.player(|_| {})),
        limits,
    };
    let black = Seat {
        player: Box::new(Script(replies.to_vec())),
        limits: Limits::default(),
    };
    Match::new(RuleSet::standard().start(), white, black)
}

async fn send(server: &ExternalServer, headers: &str, body: &Value) -> TcpStream {
    let address = server.url().split('/').nth(2).unwrap();
    let mut stream = TcpStream::connect(address).await.unwrap();
    let body = body.to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\n{headers}content-length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    stream
}

async fn post(server: &ExternalServer, headers: &str, body: &Value) -> String {
    let mut answer = String::new();
    let mut stream = send(server, headers, body).await;
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

const HEADERS: &str = "Host: 127.0.0.1:1\r\nAuthorization: Bearer secret\r\n";

fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

fn tool(name: &str, args: Value) -> Value {
    request("tools/call", json!({ "name": name, "arguments": args }))
}

async fn result(server: &ExternalServer, body: Value) -> Value {
    let answer = post(server, HEADERS, &body).await;
    let body: Value = serde_json::from_str(answer.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    body["result"].clone()
}

async fn call(server: &ExternalServer, name: &str, args: Value) -> String {
    let result = result(server, tool(name, args)).await;
    result["content"][0]["text"].as_str().unwrap().to_owned()
}

async fn wait(server: &ExternalServer) -> String {
    call(server, WAIT, json!({})).await
}

async fn play(server: &ExternalServer, mv: &str) -> String {
    call(server, "move", json!({ "move": mv })).await
}

fn moves(record: &MatchRecord) -> usize {
    record.game().unwrap().moves().len()
}

#[tokio::test]
async fn plays_a_whole_match_through_one_server() {
    let server = server(5000, 5000).await;
    let game = game(&server, Limits::default(), &["f7f6", "g7g5"]);
    let running = tokio::spawn(game.run());

    let first = wait(&server).await;
    assert!(first.starts_with("You play chess as White"), "{first}");
    assert!(first.contains("\n\nGame start. Your move.\n8 r n b q k b n r\n"));
    assert!(first.ends_with(GO_ON));
    assert_eq!(
        play(&server, "e2e5").await,
        "error: e2e5 is illegal. Call legal_moves."
    );
    assert_eq!(wait(&server).await, first);
    assert_eq!(play(&server, "e2e4").await, "ok");
    let second = wait(&server).await;
    assert!(
        second.contains("Opponent played f7f6. Your move."),
        "{second}"
    );
    assert_eq!(play(&server, "d2d4").await, "ok");
    assert!(wait(&server).await.contains("Opponent played g7g5."));
    assert_eq!(play(&server, "d1h5").await, "ok");

    let record = running.await.unwrap();
    server.finish(record.result().unwrap());
    let over = "The match is over: checkmate, white wins. Do not call more tools.";
    assert_eq!(wait(&server).await, over);
    assert_eq!(call(&server, WAIT, json!({ "cursor": "3" })).await, over);
    assert_eq!(play(&server, "a2a3").await, NOT_YOUR_TURN);
}

#[tokio::test]
async fn an_agent_that_starts_again_waits_for_the_next_match() {
    let server = server(100, 5000).await;
    assert_eq!(
        wait(&server).await,
        "No match yet. Call wait_for_turn again now with cursor 1."
    );
    server.finish(&MatchResult::Stopped);
    assert_eq!(
        wait(&server).await,
        "The match is over: stopped. Do not call more tools."
    );
    assert_eq!(
        wait(&server).await,
        "No match yet. Call wait_for_turn again now with cursor 2."
    );
    let player = server.player(|_| {});
    assert_eq!(
        wait(&server).await,
        "Not your turn yet. Call wait_for_turn again now with cursor 3."
    );
    server.finish(&MatchResult::Stopped);
    drop(player);
    assert_eq!(
        wait(&server).await,
        "The match is over: stopped. Do not call more tools."
    );
    drop(server.player(|_| {}));
    assert_eq!(
        wait(&server).await,
        "No match yet. Call wait_for_turn again now with cursor 4."
    );
}

#[tokio::test]
async fn acts_only_on_a_turn_it_has_received() {
    let server = server(5000, 5000).await;
    let game = game(&server, Limits::default(), &["e7e5"]);
    let stopper = game.stopper();
    let running = tokio::spawn(game.run());
    assert_eq!(play(&server, "e2e4").await, NOT_YOUR_TURN);
    wait(&server).await;
    assert_eq!(play(&server, "e2e4").await, "ok");
    // The same move again, or another one, before asking for the next turn.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(play(&server, "d2d4").await, NOT_YOUR_TURN);
    stopper.stop();
    assert_eq!(moves(&running.await.unwrap()), 2);
}

#[tokio::test]
async fn a_call_left_over_when_the_turn_ends_is_answered() {
    let server = server(5000, 5000).await;
    let turn = Phase::Turn {
        text: String::new(),
        heard: true,
    };
    server.shared.phase.send_replace(turn);
    let shared = server.shared.clone();
    let left = tokio::spawn(async move { shared.call("board", &json!({})).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!left.is_finished());
    server.finish(&MatchResult::Stopped);
    let answer = timeout(Duration::from_secs(5), left).await;
    assert_eq!(answer.unwrap().unwrap(), NOT_YOUR_TURN);
}

#[tokio::test]
async fn time_counts_from_the_moment_it_receives_the_turn() {
    let server = server(5000, 5000).await;
    let limits = Limits {
        turn_time: Some(Duration::from_millis(600)),
        ..Limits::default()
    };
    let running = tokio::spawn(game(&server, limits, &["e7e5"]).run());
    tokio::time::sleep(Duration::from_millis(1200)).await;
    wait(&server).await;
    assert_eq!(play(&server, "e2e4").await, "ok");
    wait(&server).await;
    let record = running.await.unwrap();
    let spent = record.events.iter().find_map(|event| match event {
        Event::Moved { ms, .. } => *ms,
        _ => None,
    });
    assert!(spent.unwrap() < 500, "{spent:?}");
    assert_eq!(
        record.result(),
        Some(&MatchResult::Forfeit {
            loser: Color::White,
            reason: ForfeitReason::Timeout
        })
    );
}

#[tokio::test]
async fn an_absent_agent_pauses_the_match() {
    let server = server(5000, 300).await;
    // A wait that the agent gave up is not its turn received.
    drop(send(&server, HEADERS, &tool(WAIT, json!({}))).await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut game = game(&server, Limits::default(), &[]);
    let retrier = game.retrier();
    let mut events = game.events();
    let running = tokio::spawn(game.run());
    loop {
        if let Event::Paused { error, .. } = events.recv().await.unwrap() {
            assert!(error.starts_with("The agent has not asked"), "{error}");
            break;
        }
    }
    let waiting = wait(&server);
    retrier.retry();
    assert!(waiting.await.contains("Your move."));
    assert_eq!(play(&server, "e2e4").await, "ok");
    assert_eq!(moves(&running.await.unwrap()), 1);
}

#[tokio::test]
async fn greets_at_any_time_and_offers_its_tools() {
    let server = server(5000, 5000).await;
    assert_eq!(server.last_call(), None);
    let hello = request("initialize", json!({ "protocolVersion": "2025-11-25" }));
    let hello = result(&server, hello).await;
    assert_eq!(hello["protocolVersion"], "2025-11-25");
    assert!(server.last_call().unwrap() < Duration::from_secs(5));
    let tools = result(&server, request("tools/list", json!({}))).await;
    let tools = tools["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|tool| &tool["name"]).collect();
    assert_eq!(names, [WAIT, "board", "legal_moves", "simulate", "move"]);
    let read_only = |tool: &Value| tool["annotations"]["readOnlyHint"] == true;
    assert!(tools[..4].iter().all(read_only) && !read_only(&tools[4]));
    let discover = post(&server, HEADERS, &request("server/discover", json!({}))).await;
    assert!(discover.contains("-32601"), "{discover}");
    let notice = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let noticed = post(&server, HEADERS, &notice).await;
    assert!(noticed.starts_with("HTTP/1.1 202"), "{noticed}");
}

#[tokio::test]
async fn rejects_strangers_and_web_pages() {
    let server = server(5000, 5000).await;
    let key = "Authorization: Bearer secret\r\n";
    for (headers, status) in [
        ("Host: 127.0.0.1:1\r\n".to_owned(), "401"),
        (
            "Host: localhost\r\nAuthorization: Bearer other\r\n".to_owned(),
            "401",
        ),
        (format!("Host: evil.example\r\n{key}"), "403"),
        (format!("Host: 127.0.0.1.evil.example:1\r\n{key}"), "403"),
        (key.to_owned(), "403"),
        (format!("{HEADERS}Origin: http://localhost\r\n"), "403"),
    ] {
        let answer = post(&server, &headers, &tool("board", json!({}))).await;
        assert!(
            answer.starts_with(&format!("HTTP/1.1 {status} ")),
            "{headers}{answer}"
        );
    }
    assert_eq!(server.last_call(), None);
}
