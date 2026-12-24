use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use benchss_arena::{
    Event, ForfeitReason, Limits, Match, MatchRecord, MatchResult, Player, PlayerError, Seat, Turn,
    intro, tool_defs,
};
use benchss_llm_players::{LlmConfig, LlmError, LlmPlayer, Protocol};
use benchss_rules::{Color, RuleSet};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

const KEY: &str = "sk-secret-123";
const START: &str = "Game start. Your move.\n";
/// A status that makes the test server hang up in the middle of its reply.
const CUT_OFF: u16 = 0;
const NUDGE: &str = "Call move to finish your turn.";

struct Request {
    head: String,
    body: Value,
}

struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

/// Answers each request with the next reply: status, extra header line and body. The header
/// `x-delay` holds the reply back that many milliseconds.
async fn serve(replies: Vec<(u16, &'static str, Value)>) -> Server {
    serve_up_to(usize::MAX, Value::Null, replies).await
}

/// The same server, but a request with a longer body gets a 400 with `rejection`.
async fn serve_up_to(
    limit: usize,
    rejection: Value,
    replies: Vec<(u16, &'static str, Value)>,
) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    tokio::spawn(async move {
        let mut replies = VecDeque::from(replies);
        while !replies.is_empty() {
            let mut stream = BufReader::new(listener.accept().await.unwrap().0);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                stream.read_line(&mut head).await.unwrap();
            }
            let head = head.to_lowercase();
            let length = head.split("content-length: ").nth(1).unwrap();
            let length = length.lines().next().unwrap().parse().unwrap();
            let mut body = vec![0; length];
            stream.read_exact(&mut body).await.unwrap();
            let body = serde_json::from_slice(&body).unwrap();
            seen.lock().unwrap().push(Request { head, body });
            let (status, header, reply) = if length > limit {
                (400, "", rejection.clone())
            } else {
                replies.pop_front().unwrap()
            };
            if let Some(delay) = header.strip_prefix("x-delay: ") {
                let delay = delay.trim().parse().unwrap();
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            if status == CUT_OFF {
                let cut = "HTTP/1.1 200 X\r\ncontent-length: 99\r\n\r\n{";
                stream.write_all(cut.as_bytes()).await.unwrap();
                continue;
            }
            let reply = reply.to_string();
            let answer = format!(
                "HTTP/1.1 {status} X\r\n{header}connection: close\r\ncontent-length: {}\r\n\r\n{reply}",
                reply.len()
            );
            // The player hangs up in the middle of a reply that is too long.
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    Server { url, requests }
}

struct Black(VecDeque<&'static str>);

impl Player for Black {
    fn name(&self) -> &str {
        "black"
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        if let Some(mv) = self.0.pop_front() {
            turn.play(mv.parse().unwrap()).unwrap();
        }
        Box::pin(async { Ok(()) })
    }
}

fn config(protocol: Protocol, url: &str) -> LlmConfig {
    LlmConfig {
        protocol,
        base_url: url.into(),
        model: "test-model".into(),
        api_key: Some(KEY.into()),
        effort: None,
        keep_history: true,
    }
}

async fn play(config: LlmConfig, black: &[&'static str]) -> MatchRecord {
    play_with(config, black, Limits::default()).await
}

async fn play_with(config: LlmConfig, black: &[&'static str], limits: Limits) -> MatchRecord {
    let rules = RuleSet::standard();
    let white = Seat {
        player: Box::new(LlmPlayer::new(config, rules.clone()).unwrap()),
        limits,
    };
    let black = Seat {
        player: Box::new(Black(black.iter().copied().collect())),
        limits: Limits::default(),
    };
    Match::new(rules.start(), white, black).run().await
}

fn standard_intro() -> String {
    intro(&RuleSet::standard(), Color::White, &Limits::default())
}

fn calls(record: &MatchRecord) -> Vec<(&str, &str)> {
    record
        .events
        .iter()
        .filter_map(|event| match event {
            Event::ToolCalled { name, args, .. } => Some((name.as_str(), args.as_str())),
            _ => None,
        })
        .collect()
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

fn error(record: &MatchRecord) -> &str {
    match record.result() {
        Some(MatchResult::Forfeit {
            loser: Color::White,
            reason: ForfeitReason::PlayerError(message),
        }) => message,
        other => panic!("{other:?}"),
    }
}

fn no_move(loser: Color) -> MatchResult {
    MatchResult::Forfeit {
        loser,
        reason: ForfeitReason::NoMove,
    }
}

fn claude(stop: &str, content: Value) -> (u16, &'static str, Value) {
    (200, "", json!({ "stop_reason": stop, "content": content }))
}

fn claude_move(mv: &str) -> (u16, &'static str, Value) {
    claude(
        "tool_use",
        json!([{ "type": "tool_use", "id": "m", "name": "move", "input": { "move": mv } }]),
    )
}

fn chat(finish: &str, message: Value) -> (u16, &'static str, Value) {
    let choices = json!([{ "finish_reason": finish, "message": message }]);
    (200, "", json!({ "choices": choices }))
}

fn chat_call(id: &str, name: &str, args: &str) -> Value {
    json!({ "id": id, "type": "function", "function": { "name": name, "arguments": args } })
}

#[tokio::test]
async fn anthropic_turns_continue_one_conversation() {
    let first = json!([
        { "type": "thinking", "thinking": "Center.", "signature": "abc==" },
        { "type": "text", "text": "Looking." },
        { "type": "tool_use", "id": "a", "name": "legal_moves", "input": { "from": "e2" } },
        { "type": "tool_use", "id": "b", "name": "simulate", "input": { "moves": "e2e5" } },
    ]);
    let server = serve(vec![
        claude("tool_use", first.clone()),
        claude_move("e2e4"),
        claude_move("g1f3"),
    ])
    .await;
    let mut config = config(Protocol::Anthropic, &server.url);
    config.effort = Some("low".into());
    let record = play(config, &["e7e5"]).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    assert_eq!(said(&record), ["Center.", "Looking."]);
    assert_eq!(
        calls(&record),
        [
            ("legal_moves", r#"{"from":"e2"}"#),
            ("simulate", r#"{"moves":"e2e5"}"#),
            ("move", r#"{"move":"e2e4"}"#),
            ("move", r#"{"move":"g1f3"}"#),
        ]
    );

    let requests = server.requests.lock().unwrap();
    assert!(requests[0].head.starts_with("post /v1/messages "));
    assert!(requests[0].head.contains(&format!("x-api-key: {KEY}\r\n")));
    assert!(
        requests[0]
            .head
            .contains("anthropic-version: 2026-10-21\r\n")
    );
    let tools: Vec<Value> = tool_defs()
        .iter()
        .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
        .collect();
    let prompt = requests[0].body["messages"][0]["content"][0]["text"].clone();
    assert!(prompt.as_str().unwrap().starts_with(START));
    let opening = json!({ "role": "user", "content": [{ "type": "text", "text": prompt }] });
    assert_eq!(
        requests[0].body,
        json!({
            "model": "test-model",
            "max_tokens": 16000,
            "cache_control": { "type": "ephemeral" },
            "output_config": { "effort": "low" },
            "thinking": { "type": "adaptive", "display": "summarized" },
            "system": standard_intro(),
            "tools": tools,
            "messages": [opening],
        })
    );
    assert_eq!(
        requests[1].body["messages"],
        json!([
            opening,
            { "role": "assistant", "content": first },
            { "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "a", "content": "e2e3 e2e4" },
                { "type": "tool_result", "tool_use_id": "b", "content": "error: step 1: e2e5 is illegal." },
            ] },
        ])
    );
    let third = requests[2].body["messages"].as_array().unwrap();
    let second = requests[1].body["messages"].as_array().unwrap();
    assert_eq!(third[..3], second[..]);
    assert_eq!(third.len(), 5);
    assert_eq!(third[4]["content"][0]["content"], "ok");
    let prompt = third[4]["content"][1]["text"].as_str().unwrap();
    assert!(prompt.starts_with("Opponent played e7e5. Your move.\n"));
}

#[tokio::test]
async fn without_history_each_turn_starts_over() {
    let server = serve(vec![claude_move("e2e4"), claude_move("g1f3")]).await;
    let mut config = config(Protocol::Anthropic, &server.url);
    config.keep_history = false;
    play(config, &["e7e5"]).await;
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests[1].body["messages"].as_array().unwrap().len(), 1);
    assert!(requests[1].body.get("thinking").is_none());
    assert!(requests[1].body.get("output_config").is_none());
}

#[tokio::test]
async fn openai_turn_with_unreadable_arguments() {
    let calls_sent = json!([
        chat_call("a", "board", ""),
        chat_call("b", "simulate", "{oops"),
    ]);
    let server = serve(vec![
        chat(
            "tool_calls",
            json!({
                "role": "assistant", "content": null, "refusal": null,
                "reasoning_content": "Hmm.", "tool_calls": calls_sent,
            }),
        ),
        chat(
            "stop",
            json!({ "content": "Go.", "tool_calls": [chat_call("c", "move", r#"{"move":"e2e4"}"#)] }),
        ),
    ])
    .await;
    let mut config = config(Protocol::OpenAi, &format!("{}/v1/", server.url));
    config.effort = Some("high".into());
    let record = play(config, &[]).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    assert_eq!(said(&record), ["Hmm.", "Go."]);
    assert_eq!(
        calls(&record),
        [
            ("board", "null"),
            ("simulate", "null"),
            ("move", r#"{"move":"e2e4"}"#)
        ]
    );
    let requests = server.requests.lock().unwrap();
    assert!(requests[0].head.starts_with("post /v1/chat/completions "));
    assert!(
        requests[0]
            .head
            .contains(&format!("authorization: bearer {KEY}\r\n"))
    );
    let tools: Vec<Value> = tool_defs()
        .iter()
        .map(|t| json!({ "type": "function", "function": t }))
        .collect();
    let messages = &requests[1].body["messages"];
    let board = messages[3]["content"].as_str().unwrap();
    assert_eq!(messages[1]["content"], format!("{START}{board}"));
    assert_eq!(
        requests[1].body,
        json!({
            "model": "test-model",
            "reasoning_effort": "high",
            "tools": tools,
            "messages": [
                { "role": "system", "content": standard_intro() },
                { "role": "user", "content": messages[1]["content"] },
                { "role": "assistant", "content": "", "reasoning_content": "Hmm.", "tool_calls": calls_sent },
                { "role": "tool", "tool_call_id": "a", "content": board },
                { "role": "tool", "tool_call_id": "b", "content": "error: simulate needs moves as text, e.g. e2e4 e7e5." },
            ],
        })
    );
}

#[tokio::test]
async fn text_protocol_reads_the_last_line() {
    let say = |text: &str| chat("stop", json!({ "role": "assistant", "content": text }));
    let server = serve(vec![
        say("I will look.\n**legal_moves e2**\n"),
        say("I like the center."),
        say("```\nMove e2e4\n```"),
        say("move g1f3"),
    ])
    .await;
    let record = play(config(Protocol::Text, &server.url), &["e7e5"]).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    assert_eq!(
        calls(&record),
        [
            ("legal_moves", r#"{"from":"e2"}"#),
            ("i", r#"{"move":"like the center."}"#),
            ("move", r#"{"move":"e2e4"}"#),
            ("move", r#"{"move":"g1f3"}"#),
        ]
    );
    let requests = server.requests.lock().unwrap();
    assert!(requests[0].body.get("tools").is_none());
    assert_eq!(
        requests[0].body["messages"][0]["content"],
        format!(
            "{}\nYou have no tool calling. End every reply with one line holding one command:\nboard\nlegal_moves\nlegal_moves e2\nsimulate e2e4 e7e5\nmove e2e4",
            standard_intro()
        )
    );
    let messages = requests[3].body["messages"].as_array().unwrap();
    let roles: Vec<&str> = messages[1..]
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        [
            "user",
            "assistant",
            "user",
            "assistant",
            "user",
            "assistant",
            "user"
        ]
    );
    assert_eq!(messages[3]["content"], "e2e3 e2e4");
    let last = messages[7]["content"].as_str().unwrap();
    assert!(last.starts_with("ok\nOpponent played e7e5. Your move.\n"));
}

#[tokio::test]
async fn three_replies_without_a_call_lose_the_turn() {
    let talk = || claude("end_turn", json!([{ "type": "text", "text": "Hm" }]));
    let server = serve(vec![talk(), talk(), talk()]).await;
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert_eq!(record.result(), Some(&no_move(Color::White)));
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[2].body["messages"][4]["content"],
        json!([{ "type": "text", "text": NUDGE }])
    );
}

#[tokio::test]
async fn a_retried_turn_starts_with_the_same_request() {
    let rejected = || (401, "", json!({ "error": { "message": "bad key" } }));
    let board = json!([{ "type": "tool_use", "id": "b", "name": "board", "input": {} }]);
    let chat_turn = |id: &str, name: &str, args: &str| {
        chat(
            "tool_calls",
            json!({ "content": "", "tool_calls": [chat_call(id, name, args)] }),
        )
    };
    let line = |text: &str| chat("stop", json!({ "content": text }));
    for (protocol, look, first, second) in [
        (
            Protocol::Anthropic,
            claude("tool_use", board),
            claude_move("e2e4"),
            claude_move("g1f3"),
        ),
        (
            Protocol::OpenAi,
            chat_turn("b", "board", "{}"),
            chat_turn("m", "move", r#"{"move":"e2e4"}"#),
            chat_turn("n", "move", r#"{"move":"g1f3"}"#),
        ),
        (
            Protocol::Text,
            line("board"),
            line("move e2e4"),
            line("move g1f3"),
        ),
    ] {
        let server = serve(vec![first, look.clone(), rejected(), look, second]).await;
        let rules = RuleSet::standard();
        let limits = Limits::default();
        let player = LlmPlayer::new(config(protocol, &server.url), rules.clone()).unwrap();
        let white = Seat {
            player: Box::new(player),
            limits,
        };
        let black = Seat {
            player: Box::new(Black(["e7e5"].into())),
            limits,
        };
        let mut game = Match::new(rules.start(), white, black);
        let (retrier, mut events) = (game.retrier(), game.events());
        let running = tokio::spawn(game.run());
        while let Ok(event) = events.recv().await {
            if matches!(event, Event::Paused { .. }) {
                retrier.retry();
            }
        }
        let record = running.await.unwrap();
        assert_eq!(record.game().unwrap().moves().len(), 3, "{protocol:?}");
        let requests = server.requests.lock().unwrap();
        assert_eq!(requests.len(), 5);
        assert_eq!(requests[1].body, requests[3].body, "{protocol:?}");
    }
}

#[tokio::test]
async fn an_empty_reply_is_nudged() {
    let server = serve(vec![claude("end_turn", json!([])), claude_move("e2e4")]).await;
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    let requests = server.requests.lock().unwrap();
    let messages = requests[1].body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["content"][1]["text"], NUDGE);
}

#[tokio::test]
async fn cut_off_replies_are_retried_after_a_second() {
    let server = serve(vec![(CUT_OFF, "", Value::Null), claude_move("e2e4")]).await;
    let started = Instant::now();
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    assert!(started.elapsed().as_millis() >= 1000);
}

#[tokio::test]
async fn long_server_errors_are_cut() {
    let reply = json!({ "error": { "message": "é".repeat(900) } });
    let server = serve(vec![(400, "", reply)]).await;
    let record = play(config(Protocol::OpenAi, &server.url), &[]).await;
    assert_eq!(error(&record).chars().count(), 300);
}

#[tokio::test]
async fn huge_replies_are_cut_off() {
    let huge = || Value::String("x".repeat(17 * 1024 * 1024));
    let server = serve(vec![(200, "", huge()), claude_move("e2e4")]).await;
    let error = pause(config(Protocol::Anthropic, &server.url), Limits::default()).await;
    assert_eq!(error.unwrap(), "the reply is over 16 MB");
    assert_eq!(server.requests.lock().unwrap().len(), 1);

    let server = serve(vec![(401, "", huge())]).await;
    let error = pause(config(Protocol::Anthropic, &server.url), Limits::default()).await;
    let error = error.unwrap();
    assert!(error.starts_with("401 Unauthorized: \"xxx"), "{error}");
    assert_eq!(error.chars().count(), 300);
}

#[tokio::test]
async fn abnormal_stops_are_errors() {
    let partial = json!([{ "type": "tool_use", "id": "m", "name": "move", "input": {} }]);
    for (protocol, reply, expected) in [
        (
            Protocol::Anthropic,
            claude("refusal", json!([])),
            "the model stopped: refusal",
        ),
        (
            Protocol::Anthropic,
            claude("max_tokens", partial),
            "the model stopped: max_tokens",
        ),
        (
            Protocol::OpenAi,
            chat("length", json!({ "content": "" })),
            "the model stopped: length",
        ),
        (
            Protocol::Anthropic,
            (200, "", json!({})),
            "the server sent no message",
        ),
        (
            Protocol::Anthropic,
            (200, "", json!({ "error": { "message": "overloaded" } })),
            "overloaded",
        ),
        (
            Protocol::OpenAi,
            (200, "", json!({})),
            "the server sent no message",
        ),
        (
            Protocol::OpenAi,
            (200, "", json!({ "error": { "message": "no credits" } })),
            "no credits",
        ),
    ] {
        let server = serve(vec![reply]).await;
        let record = play(config(protocol, &server.url), &[]).await;
        assert_eq!(error(&record), expected);
        assert!(calls(&record).is_empty());
    }
}

#[tokio::test]
async fn an_error_inside_a_good_reply_is_cut_and_never_leaks_the_key() {
    let message = format!("bad key {KEY} {}", "x".repeat(900));
    let server = serve(vec![(200, "", json!({ "error": { "message": message } }))]).await;
    let record = play(config(Protocol::OpenAi, &server.url), &[]).await;
    assert!(error(&record).starts_with("bad key *** x"));
    assert_eq!(error(&record).chars().count(), 300);
}

#[tokio::test]
async fn a_rejected_key_is_not_retried_nor_leaked() {
    let message = format!("bad key {KEY}");
    let server = serve(vec![
        (401, "", json!({ "error": { "message": message } })),
        claude_move("e2e4"),
    ])
    .await;
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert_eq!(error(&record), "401 Unauthorized: bad key ***");
    assert_eq!(server.requests.lock().unwrap().len(), 1);
    assert!(!serde_json::to_string(&record).unwrap().contains(KEY));
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let server = serve(vec![
        (307, "location: /elsewhere\r\n", json!("moved")),
        claude_move("e2e4"),
    ])
    .await;
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert!(error(&record).starts_with("307 "));
    assert_eq!(server.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn busy_servers_are_retried() {
    let busy = |header| (429, header, json!({ "error": "busy" }));
    let server = serve(vec![busy("retry-after: 0\r\n"), claude_move("e2e4")]).await;
    let started = Instant::now();
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    assert!(started.elapsed().as_millis() < 900);
    let retrying = Event::Retrying {
        color: Color::White,
        error: "429 Too Many Requests: busy".into(),
        ms: 0,
    };
    assert!(record.events.contains(&retrying));

    let overloaded = (529, "retry-after: 0\r\n", json!({ "error": "busy" }));
    let server = serve(vec![overloaded, claude_move("e2e4")]).await;
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    let told =
        |event: &Event| matches!(event, Event::Retrying { error, .. } if error == "529: busy");
    assert!(record.events.iter().any(told));

    let server = serve((0..6).map(|_| busy("retry-after: 0\r\n")).collect()).await;
    let record = play(config(Protocol::Anthropic, &server.url), &[]).await;
    assert_eq!(error(&record), "429 Too Many Requests: busy");
    assert_eq!(server.requests.lock().unwrap().len(), 5);
}

fn seconds(turn_time: f64) -> Limits {
    Limits {
        turn_time: Some(Duration::from_secs_f64(turn_time)),
        ..Limits::default()
    }
}

#[tokio::test]
async fn a_turn_that_ends_while_retrying_is_the_servers_failure() {
    let busy = (429, "retry-after: 0\r\n", json!({ "error": "busy" }));
    let hangs = (200, "x-delay: 60000\r\n", Value::Null);
    let server = serve(vec![busy, hangs]).await;
    let config = config(Protocol::Anthropic, &server.url);
    let record = play_with(config, &[], seconds(0.6)).await;
    assert_eq!(error(&record), "429 Too Many Requests: busy");
}

#[tokio::test]
async fn failed_attempts_and_waits_do_not_spend_the_turn() {
    let slow = |header, (status, _, reply): (u16, &'static str, Value)| (status, header, reply);
    let busy = (503, "", json!({ "error": "busy" }));
    let server = serve(vec![
        slow("x-delay: 1000\r\n", busy),
        slow("x-delay: 700\r\n", claude_move("e2e4")),
    ])
    .await;
    let started = Instant::now();
    let config = config(Protocol::Anthropic, &server.url);
    let record = play_with(config, &[], seconds(1.5)).await;
    assert!(started.elapsed() >= Duration::from_millis(2700));
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    let ms = record.events.iter().find_map(|event| match event {
        Event::Moved { ms, .. } => *ms,
        _ => None,
    });
    assert!((700..1700).contains(&ms.unwrap()), "{ms:?}");
}

fn messages(server: &Server) -> Vec<Vec<Value>> {
    let requests = server.requests.lock().unwrap();
    let messages = |request: &Request| request.body["messages"].as_array().unwrap().clone();
    requests.iter().map(messages).collect()
}

#[tokio::test]
async fn a_full_context_starts_a_new_conversation() {
    let long = "x".repeat(4000);
    let error = |message: &str| json!({ "error": { "message": message } });
    let anthropic = "prompt is too long: 215000 tokens > 200000 maximum";
    let coded = json!({ "error": { "message": "Too big.", "code": "context_length_exceeded" } });
    let openai = "This model's maximum context length is 8192 tokens. However, you requested 9000";
    let llama = "the request exceeds the available context size. try increasing the context size";
    for (protocol, rejection) in [
        (Protocol::Anthropic, error(anthropic)),
        (Protocol::OpenAi, coded),
        (
            Protocol::OpenAi,
            json!({ "object": "error", "message": openai }),
        ),
        (Protocol::Text, error(llama)),
    ] {
        let turn = |mv: &str, said: &str| match protocol {
            Protocol::Anthropic => claude(
                "tool_use",
                json!([
                    { "type": "text", "text": said },
                    { "type": "tool_use", "id": mv, "name": "move", "input": { "move": mv } },
                ]),
            ),
            Protocol::OpenAi => {
                let call = chat_call(mv, "move", &json!({ "move": mv }).to_string());
                chat(
                    "tool_calls",
                    json!({ "content": said, "tool_calls": [call] }),
                )
            }
            Protocol::Text => chat("stop", json!({ "content": format!("{said}\nmove {mv}") })),
        };
        let replies = vec![turn("e2e4", &long), turn("g1f3", ""), turn("f1c4", "")];
        let server = serve_up_to(5000, rejection, replies).await;
        let record = play(config(protocol, &server.url), &["e7e5", "b8c6"]).await;
        assert_eq!(record.result(), Some(&no_move(Color::Black)));
        assert_eq!(record.game().unwrap().moves().len(), 5, "{protocol:?}");
        let sent = messages(&server);
        assert_eq!(sent.len(), 4, "{protocol:?}");
        assert_eq!(sent[2].len(), sent[0].len());
        let prompt = sent[2].last().unwrap().to_string();
        assert!(prompt.contains("Opponent played e7e5. Your move."));
        assert!(sent[3].starts_with(&sent[2]), "{protocol:?}");
    }
}

#[tokio::test]
async fn a_new_conversation_keeps_the_calls_already_counted() {
    let thinks = json!([
        { "type": "text", "text": "x".repeat(4000) },
        { "type": "tool_use", "id": "b", "name": "board", "input": {} },
    ]);
    let looks = json!([{ "type": "tool_use", "id": "l", "name": "legal_moves", "input": {} }]);
    let replies = vec![
        claude("tool_use", thinks),
        claude("tool_use", looks),
        claude_move("e2e4"),
    ];
    let rejection = json!({ "error": { "message": "prompt is too long" } });
    let server = serve_up_to(5000, rejection, replies).await;
    let limits = Limits {
        tool_calls: 3,
        ..Limits::default()
    };
    let record = play_with(config(Protocol::Anthropic, &server.url), &[], limits).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
    let names: Vec<&str> = calls(&record).iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["board", "legal_moves", "move"]);
    let sent = messages(&server);
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[2], sent[0]);
    assert!(sent[3][2].to_string().contains("1 call left. Call move."));
}

/// The error that pauses the first turn.
async fn pause(config: LlmConfig, limits: Limits) -> Option<String> {
    let rules = RuleSet::standard();
    let white = Seat {
        player: Box::new(LlmPlayer::new(config, rules.clone()).unwrap()),
        limits,
    };
    let black = Seat {
        player: Box::new(Black(VecDeque::new())),
        limits,
    };
    let mut game = Match::new(rules.start(), white, black);
    let (_retrier, stopper, mut events) = (game.retrier(), game.stopper(), game.events());
    tokio::spawn(game.run());
    while let Ok(event) = events.recv().await {
        if let Event::Paused { error, .. } = event {
            stopper.stop();
            return Some(error);
        }
    }
    None
}

#[tokio::test]
async fn a_context_that_is_full_twice_is_a_technical_error() {
    let rejection = json!({ "error": { "message": "prompt is too long" } });
    let server = serve_up_to(0, rejection, vec![claude_move("e2e4")]).await;
    let error = pause(config(Protocol::Anthropic, &server.url), Limits::default()).await;
    assert_eq!(error.unwrap(), "400 Bad Request: prompt is too long");
    assert_eq!(server.requests.lock().unwrap().len(), 2);

    let full = || claude("model_context_window_exceeded", json!([]));
    let server = serve(vec![full(), full(), claude_move("e2e4")]).await;
    let error = pause(config(Protocol::Anthropic, &server.url), Limits::default()).await;
    let expected = "the model stopped: model_context_window_exceeded";
    assert_eq!(error.unwrap(), expected);
    assert_eq!(server.requests.lock().unwrap().len(), 2);

    let slow = (200, "x-delay: 1000\r\n", full().2);
    let server = serve(vec![
        slow,
        (200, "x-delay: 1000\r\n", claude_move("e2e4").2),
    ])
    .await;
    let config = config(Protocol::Anthropic, &server.url);
    let record = play_with(config, &[], seconds(1.6)).await;
    assert_eq!(record.result(), Some(&no_move(Color::Black)));
}

#[test]
fn bad_configurations_are_rejected() {
    let new = |config| LlmPlayer::new(config, RuleSet::standard()).err().unwrap();
    for url in ["", "api.openai.com", "file:///etc"] {
        assert!(matches!(
            new(config(Protocol::OpenAi, url)),
            LlmError::InvalidUrl(_)
        ));
    }
    for url in [
        "http://localhost@example.com",
        "https://:secret@example.com",
    ] {
        let error = new(config(Protocol::OpenAi, url));
        assert!(matches!(error, LlmError::Credentials), "{url}");
    }
    for url in [
        "http://api.openai.com/v1",
        "http://192.168.1.5:8080",
        "http://[2001:db8::1]",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
        "http://0.0.0.0",
        "HTTP://API.OPENAI.COM",
    ] {
        let mut remote = config(Protocol::OpenAi, url);
        assert!(matches!(new(remote.clone()), LlmError::ExposedKey), "{url}");
        for no_key in [None, Some(String::new())] {
            remote.api_key = no_key;
            assert!(LlmPlayer::new(remote.clone(), RuleSet::standard()).is_ok());
        }
    }
    for url in [
        "https://api.openai.com/v1",
        "http://localhost:11434/v1",
        "http://LOCALHOST",
        "http://127.0.0.1:1",
        "http://127.8.0.1",
        "http://[::1]:8080",
        "http://[::ffff:127.0.0.1]",
    ] {
        let config = config(Protocol::OpenAi, url);
        assert!(LlmPlayer::new(config, RuleSet::standard()).is_ok(), "{url}");
    }
    let mut bad_key = config(Protocol::OpenAi, "http://localhost");
    bad_key.api_key = Some("a\nb".into());
    assert!(matches!(new(bad_key), LlmError::InvalidKey));
}
