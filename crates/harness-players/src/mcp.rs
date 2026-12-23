use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use benchss_arena::{Turn, tool_defs};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::timeout;

const READ_TIME: Duration = Duration::from_secs(10);
const MAX_HEAD: u64 = 64 * 1024;
const MAX_BODY: usize = 1024 * 1024;
const NOT_FOUND: i32 = -32601;

/// The MCP server of one turn; dropping it closes the port and every connection.
pub(crate) struct Server {
    url: String,
    token: String,
    requests: mpsc::Receiver<Request>,
    _tasks: JoinSet<()>,
}

/// A JSON-RPC message waiting for its answer; `None` answers a notification.
pub(crate) struct Request {
    message: Value,
    reply: oneshot::Sender<Option<Value>>,
}

impl Server {
    pub(crate) async fn start() -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let url = format!("http://{}/mcp", listener.local_addr()?);
        // RandomState is seeded by the operating system, so two of its hashes make a secret.
        let token = format!(
            "{:016x}{:016x}",
            RandomState::new().hash_one(0),
            RandomState::new().hash_one(1)
        );
        let (sender, requests) = mpsc::channel(8);
        let mut tasks = JoinSet::new();
        tasks.spawn(accept(listener, format!("Bearer {token}"), sender));
        Ok(Server {
            url,
            token,
            requests,
            _tasks: tasks,
        })
    }

    /// The `--mcp-config` value that points Claude Code here.
    pub(crate) fn config(&self) -> String {
        json!({ "mcpServers": { "chess": {
            "type": "http",
            "url": self.url,
            "headers": { "Authorization": format!("Bearer {}", self.token) },
        } } })
        .to_string()
    }

    pub(crate) async fn next(&mut self) -> Request {
        match self.requests.recv().await {
            Some(request) => request,
            None => std::future::pending().await,
        }
    }
}

impl Request {
    pub(crate) fn answer(self, turn: &mut Turn<'_>) {
        let _ = self.reply.send(answer(&self.message, turn));
    }
}

fn answer(message: &Value, turn: &mut Turn<'_>) -> Option<Value> {
    let id = message.get("id")?;
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "benchss", "version": env!("CARGO_PKG_VERSION") },
        }),
        "tools/list" => {
            let tools: Vec<Value> = tool_defs()
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": tool.parameters,
                    })
                })
                .collect();
            json!({ "tools": tools })
        }
        "tools/call" => {
            let text = turn.call(params["name"].as_str().unwrap_or(""), &params["arguments"]);
            json!({ "content": [{ "type": "text", "text": text }] })
        }
        method => {
            let error = json!({ "code": NOT_FOUND, "message": format!("unknown method {method}") });
            return Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

async fn accept(listener: TcpListener, secret: String, sender: mpsc::Sender<Request>) {
    let mut connections = JoinSet::new();
    loop {
        if let Ok((stream, _)) = listener.accept().await {
            let (secret, sender) = (secret.clone(), sender.clone());
            connections.spawn(async move {
                let _ = serve(stream, &secret, &sender).await;
            });
        }
        while connections.try_join_next().is_some() {}
    }
}

/// Answers the single request of a connection and closes it.
async fn serve(stream: TcpStream, secret: &str, sender: &mpsc::Sender<Request>) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    let (status, body) = match timeout(READ_TIME, read_request(&mut stream, secret)).await?? {
        Err(status) => (status, None),
        Ok(message) => {
            let (reply, answer) = oneshot::channel();
            let _ = sender.send(Request { message, reply }).await;
            match answer.await {
                Ok(Some(body)) => ("200 OK", Some(body)),
                Ok(None) => ("202 Accepted", None),
                Err(_) => ("503 Service Unavailable", None),
            }
        }
    };
    let body = body.map_or(String::new(), |body| body.to_string());
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all((head + &body).as_bytes()).await?;
    stream.shutdown().await
}

async fn read_request(
    stream: &mut BufReader<TcpStream>,
    secret: &str,
) -> io::Result<Result<Value, &'static str>> {
    let mut head = (&mut *stream).take(MAX_HEAD).lines();
    let start = head.next_line().await?.unwrap_or_default();
    let mut authorized = false;
    let mut length = 0;
    while let Some(line) = head.next_line().await?.filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        if name.eq_ignore_ascii_case("authorization") {
            authorized = value.trim() == secret;
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap_or(usize::MAX);
        }
    }
    if !authorized {
        return Ok(Err("401 Unauthorized"));
    }
    if !start.starts_with("POST ") {
        return Ok(Err("405 Method Not Allowed"));
    }
    if length > MAX_BODY {
        return Ok(Err("413 Content Too Large"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body).map_err(|_| "400 Bad Request"))
}
