use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use benchss_arena::{MatchResult, Player, PlayerError, Turn, intro, turn_prompt};
use benchss_rules::Color;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep_until, timeout};

use crate::mcp::{self, Request, Server};

const WAIT: &str = "wait_for_turn";
const NOT_YOUR_TURN: &str = "error: it is not your turn. Call wait_for_turn.";
const GO_ON: &str = "After your move, call wait_for_turn again. If your context is getting full, compact it: this tool always gives you the rules and the current position.";
/// Several agents give up on a call after 60 seconds.
const LONGEST_WAIT: Duration = Duration::from_secs(45);
const PATIENCE: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(250);

/// The MCP server that a person connects their own agent to. It outlives the matches; clones
/// share it, and dropping the last one closes it.
#[derive(Clone)]
pub struct ExternalServer {
    shared: Arc<Shared>,
    url: String,
    _task: Arc<JoinSet<()>>,
}

struct Shared {
    phase: watch::Sender<Phase>,
    calls: mpsc::Sender<Call>,
    /// The calls of the turn in progress, for its player.
    inbox: tokio::sync::Mutex<mpsc::Receiver<Call>>,
    cursor: AtomicU64,
    seen: Mutex<Option<Instant>>,
    longest_wait: Duration,
    patience: Duration,
}

/// What `wait_for_turn` answers.
#[derive(Debug)]
enum Phase {
    NoMatch,
    NotYourTurn,
    Turn { text: String, heard: bool },
    Over { text: String, heard: bool },
}

struct Call {
    name: String,
    args: Value,
    reply: oneshot::Sender<String>,
}

impl ExternalServer {
    /// Listens on a port of this computer, or on any free one for 0, for whoever knows `token`.
    pub async fn start(port: u16, token: String) -> io::Result<ExternalServer> {
        ExternalServer::open(port, token, LONGEST_WAIT, PATIENCE).await
    }

    async fn open(
        port: u16,
        token: String,
        longest_wait: Duration,
        patience: Duration,
    ) -> io::Result<ExternalServer> {
        let mut server = Server::open(port, token).await?;
        let url = server.url.clone();
        let (calls, inbox) = mpsc::channel(8);
        let shared = Arc::new(Shared {
            phase: watch::Sender::new(Phase::NoMatch),
            calls,
            inbox: tokio::sync::Mutex::new(inbox),
            cursor: AtomicU64::new(0),
            seen: Mutex::new(None),
            longest_wait,
            patience,
        });
        let mut task = JoinSet::new();
        let state = shared.clone();
        task.spawn(async move {
            let mut answers = JoinSet::new();
            loop {
                let request = server.next().await;
                *state.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                answers.spawn(answer(state.clone(), request));
                while answers.try_join_next().is_some() {}
            }
        });
        Ok(ExternalServer {
            shared,
            url,
            _task: Arc::new(task),
        })
    }

    /// The address to give to the agent.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// How long ago the agent last called, if it ever did.
    pub fn last_call(&self) -> Option<Duration> {
        let seen = self
            .shared
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        seen.map(|at| at.elapsed())
    }

    /// The connected agent as the player of one match; only one can play at a time. `taken` runs
    /// when it receives each of its turns, which is when its time starts to count.
    pub fn player(&self, taken: impl Fn(Color) + Send + Sync + 'static) -> ExternalPlayer {
        self.shared.phase.send_replace(Phase::NotYourTurn);
        ExternalPlayer {
            server: self.clone(),
            taken: Box::new(taken),
        }
    }

    /// Tells the agent how the match ended.
    pub fn finish(&self, result: &MatchResult) {
        let text = format!(
            "The match is over: {}. Do not call more tools.",
            describe(result)
        );
        self.shared
            .phase
            .send_replace(Phase::Over { text, heard: false });
    }
}

/// An agent that a person runs, playing through an [`ExternalServer`].
pub struct ExternalPlayer {
    server: ExternalServer,
    taken: Box<dyn Fn(Color) + Send + Sync>,
}

impl ExternalPlayer {
    async fn play(&mut self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        let shared = &self.server.shared;
        let mut inbox = shared.inbox.lock().await;
        // A call left over from an earlier turn must not play this one.
        while inbox.try_recv().is_ok() {}
        let rules = turn.game().position().rules();
        let text = format!(
            "{}\n\n{}\n\n{GO_ON}",
            intro(rules, turn.color(), turn.limits()),
            turn_prompt(turn)
        );
        shared
            .phase
            .send_replace(Phase::Turn { text, heard: false });
        let _over = TurnOver(shared);
        self.wait_until_heard(turn).await?;
        (self.taken)(turn.color());
        while !turn.over() {
            let Some(call) = inbox.recv().await else {
                break;
            };
            let _ = call.reply.send(turn.call(&call.name, &call.args));
        }
        Ok(())
    }

    /// Waits for the agent to receive the turn, without counting that time against it.
    async fn wait_until_heard(&self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        let shared = &self.server.shared;
        let mut phase = shared.phase.subscribe();
        let started = Instant::now();
        let mut counted = Instant::now();
        loop {
            let heard = |phase: &Phase| matches!(phase, Phase::Turn { heard: true, .. });
            let heard = timeout(TICK, phase.wait_for(heard)).await.is_ok();
            turn.give_back(counted.elapsed());
            counted = Instant::now();
            if heard {
                return Ok(());
            }
            if started.elapsed() >= shared.patience {
                return Err(PlayerError::technical(format!(
                    "The agent has not asked for its turn in {} seconds. Give it the message again, then retry.",
                    shared.patience.as_secs()
                )));
            }
        }
    }
}

impl Player for ExternalPlayer {
    fn name(&self) -> &str {
        "External agent"
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        Box::pin(self.play(turn))
    }
}

impl Drop for ExternalPlayer {
    fn drop(&mut self) {
        // The end of the match may be told before, and its agent still has to hear it.
        self.server.shared.phase.send_if_modified(|phase| {
            let untold = !matches!(phase, Phase::Over { .. });
            if untold {
                *phase = Phase::NoMatch;
            }
            untold
        });
    }
}

/// Ends the turn for the agent however it ends, also when its time runs out.
struct TurnOver<'a>(&'a Shared);

impl Drop for TurnOver<'_> {
    fn drop(&mut self) {
        self.0.phase.send_replace(Phase::NotYourTurn);
    }
}

async fn answer(shared: Arc<Shared>, request: Request) {
    let Request { message, mut reply } = request;
    let Some(id) = message.get("id") else {
        let _ = reply.send(None);
        return;
    };
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or("") {
        "initialize" => mcp::greeting(params),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let args = &params["arguments"];
            let text = match params["name"].as_str().unwrap_or("") {
                WAIT => {
                    let text = tokio::select! {
                        text = shared.wait(args) => text,
                        () = reply.closed() => return,
                    };
                    shared.mark_heard(&text);
                    text
                }
                name => shared.call(name, args).await,
            };
            mcp::said(&text)
        }
        method => {
            let _ = reply.send(Some(mcp::unknown(id, method)));
            return;
        }
    };
    let _ = reply.send(Some(mcp::success(id, result)));
}

impl Shared {
    async fn wait(&self, args: &Value) -> String {
        // An agent that starts again after a match has no cursor, and waits for the next one.
        let fresh = args["cursor"].as_str().unwrap_or("").is_empty();
        let deadline = tokio::time::Instant::now() + self.longest_wait;
        let mut phase = self.phase.subscribe();
        loop {
            let state = match &*phase.borrow_and_update() {
                Phase::Turn { text, .. } => return text.clone(),
                Phase::Over { text, heard } if !(fresh && *heard) => return text.clone(),
                Phase::Over { .. } | Phase::NoMatch => "No match yet.",
                Phase::NotYourTurn => "Not your turn yet.",
            };
            tokio::select! {
                _ = phase.changed() => {}
                () = sleep_until(deadline) => {
                    // Some agents stop when they see themselves repeat the same call.
                    let cursor = self.cursor.fetch_add(1, Ordering::Relaxed) + 1;
                    return format!("{state} Call wait_for_turn again now with cursor {cursor}.");
                }
            }
        }
    }

    fn mark_heard(&self, answer: &str) {
        self.phase.send_if_modified(|phase| match phase {
            Phase::Turn { text, heard } | Phase::Over { text, heard }
                if !*heard && text == answer =>
            {
                *heard = true;
                true
            }
            _ => false,
        });
    }

    /// Runs a tool on the turn in progress. An agent that has not received the turn cannot act on
    /// it, so a move sent twice is never played in the next one.
    async fn call(&self, name: &str, args: &Value) -> String {
        if !matches!(*self.phase.borrow(), Phase::Turn { heard: true, .. }) {
            return NOT_YOUR_TURN.to_owned();
        }
        let (reply, answer) = oneshot::channel();
        let call = Call {
            name: name.to_owned(),
            args: args.clone(),
            reply,
        };
        let _ = self.calls.send(call).await;
        let mut phase = self.phase.subscribe();
        tokio::select! {
            biased;
            answer = answer => answer.unwrap_or_else(|_| NOT_YOUR_TURN.to_owned()),
            // A call that arrives as the turn ends stays in the inbox, where nobody reads it.
            _ = phase.wait_for(|phase| !matches!(phase, Phase::Turn { .. })) => {
                NOT_YOUR_TURN.to_owned()
            }
        }
    }
}

/// The tools of a match, plus the one that waits. The hints spare the user from approving each call.
fn tools() -> Vec<Value> {
    let mut tools = mcp::tools();
    tools.insert(
        0,
        json!({
            "name": WAIT,
            "description": "Wait for your turn. Call it first and after every move, until the match is over.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cursor": { "type": "string", "description": "The cursor from the last answer, if any" },
                },
            },
        }),
    );
    for tool in &mut tools {
        tool["annotations"] = if tool["name"] == "move" {
            json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false })
        } else {
            json!({ "readOnlyHint": true, "openWorldHint": false })
        };
    }
    tools
}

/// The result in fixed words: the agent may have a terminal, so no text from others reaches it.
fn describe(result: &MatchResult) -> String {
    let name = |color| match color {
        Color::White => "white",
        Color::Black => "black",
    };
    match (result, result.winner()) {
        (MatchResult::Stopped, _) => "stopped".to_owned(),
        (MatchResult::Rules { outcome, .. }, Some(winner)) => {
            format!("{outcome}, {} wins", name(winner))
        }
        (MatchResult::Rules { outcome, .. }, None) => format!("{outcome}, draw"),
        (MatchResult::Forfeit { loser, .. }, winner) => format!(
            "{} forfeits, {} wins",
            name(*loser),
            winner.map_or("nobody", name)
        ),
    }
}

#[cfg(test)]
mod tests;
