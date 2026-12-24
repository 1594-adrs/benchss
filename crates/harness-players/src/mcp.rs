use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use benchss_arena::{ToolDef, Turn, tool_defs};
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

/// A local MCP server; dropping it closes the port and every connection.
pub(crate) struct Server {
    pub(crate) url: String,
    token: String,
    requests: mpsc::Receiver<Request>,
    _tasks: JoinSet<()>,
}

/// A JSON-RPC message waiting for its answer; `None` answers a notification.
pub(crate) struct Request {
    pub(crate) message: Value,
    pub(crate) reply: oneshot::Sender<Option<Value>>,
}

impl Server {
    pub(crate) async fn start() -> io::Result<Server> {
        // RandomState is seeded by the operating system, so two of its hashes make a secret.
        let token = format!(
            "{:016x}{:016x}",
            RandomState::new().hash_one(0),
            RandomState::new().hash_one(1)
        );
        Server::open(0, token).await
    }

    /// Listens on a port of this computer, or on any free one for 0.
    pub(crate) async fn open(port: u16, token: String) -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let url = format!("http://{}/mcp", listener.local_addr()?);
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
        "initialize" => greeting(params),
        "tools/list" => {
            json!({ "tools": tools() })
        }
        "tools/call" => {
            said(&turn.call(params["name"].as_str().unwrap_or(""), &params["arguments"]))
        }
        method => return Some(unknown(id, method)),
    };
    Some(success(id, result))
}

pub(crate) fn greeting(params: &Value) -> Value {
    json!({
        "protocolVersion": params["protocolVersion"],
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "benchss", "version": env!("CARGO_PKG_VERSION") },
    })
}

pub(crate) fn tools() -> Vec<Value> {
    let tool = |tool: &ToolDef| {
        json!({
            "name": tool.name,
            "description": tool.description,
            "inputSchema": tool.parameters,
        })
    };
    tool_defs().iter().map(tool).collect()
}

/// The result of a tool that answers with a text.
pub(crate) fn said(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

pub(crate) fn success(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub(crate) fn unknown(id: &Value, method: &str) -> Value {
    let error = json!({ "code": NOT_FOUND, "message": format!("unknown method {method}") });
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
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
            let answer = tokio::select! {
                answer = answer => answer,
                () = hung_up(&mut stream) => return Ok(()),
            };
            match answer {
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

/// Ends when the client closes the connection.
async fn hung_up(stream: &mut BufReader<TcpStream>) {
    while let Ok(bytes) = stream.fill_buf().await
        && !bytes.is_empty()
    {
        let read = bytes.len();
        stream.consume(read);
    }
}

/// Whether a `Host` header names this computer, so that no web page can reach it by another name.
fn is_local(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

async fn read_request(
    stream: &mut BufReader<TcpStream>,
    secret: &str,
) -> io::Result<Result<Value, &'static str>> {
    let mut head = (&mut *stream).take(MAX_HEAD).lines();
    let start = head.next_line().await?.unwrap_or_default();
    let mut authorized = false;
    let mut from_a_page = false;
    let mut local = false;
    let mut length = 0;
    while let Some(line) = head.next_line().await?.filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        if name.eq_ignore_ascii_case("authorization") {
            authorized = value.trim() == secret;
        } else if name.eq_ignore_ascii_case("origin") {
            from_a_page = true;
        } else if name.eq_ignore_ascii_case("host") {
            local = is_local(value.trim());
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap_or(usize::MAX);
        }
    }
    if from_a_page || !local {
        return Ok(Err("403 Forbidden"));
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
