//! A stand-in for `claude -p` in tests: its file name picks what it does.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{Value, json};

struct Mcp {
    address: String,
    secret: String,
}

impl Mcp {
    fn send(&self, verb: &str, secret: &str, body: &Value) -> String {
        let body = body.to_string();
        let mut stream = TcpStream::connect(&self.address).unwrap();
        write!(
            stream,
            "{verb} /mcp HTTP/1.1\r\nhost: 127.0.0.1\r\nAuthorization: {secret}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn request(&self, method: &str, params: Value) -> String {
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
        self.send("POST", &self.secret, &body)
    }

    fn call(&self, name: &str, args: Value) -> String {
        self.request("tools/call", json!({ "name": name, "arguments": args }))
    }
}

fn say(text: &str) {
    let content = json!([{ "type": "thinking", "thinking": "" }, { "type": "text", "text": text }]);
    println!(
        "{}",
        json!({ "type": "assistant", "message": { "content": content } })
    );
}

fn main() {
    let path = std::env::current_exe().unwrap();
    let mode = path.file_stem().unwrap().to_string_lossy().into_owned();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].clone()
    };
    let config: Value = serde_json::from_str(&after("--mcp-config")).unwrap();
    let server = &config["mcpServers"]["chess"];
    let url = server["url"].as_str().unwrap();
    let mcp = Mcp {
        address: url
            .strip_prefix("http://")
            .and_then(|url| url.strip_suffix("/mcp"))
            .unwrap()
            .to_owned(),
        secret: server["headers"]["Authorization"]
            .as_str()
            .unwrap()
            .to_owned(),
    };
    let mut prompt = String::new();
    std::io::stdin().read_to_string(&mut prompt).unwrap();
    match mode.trim_end_matches("-pause") {
        "plays" => {
            say(&prompt);
            say(&after("--system-prompt"));
            say(&format!("{} {}", after("--model"), after("--effort")));
            say(&mcp.request("initialize", json!({ "protocolVersion": "2025-11-25" })));
            say(&mcp.request("tools/list", json!({})));
            say(&mcp.call("legal_moves", json!({ "from": "e2" })));
            mcp.call("move", json!({ "move": "e2e4" }));
            std::thread::sleep(Duration::from_secs(60));
        }
        "lags" => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(30));
                say("Now the pawn.");
            });
            mcp.call("move", json!({ "move": "e2e4" }));
            std::thread::sleep(Duration::from_secs(60));
        }
        "waits" => {
            println!(
                "{}",
                json!({ "type": "system", "subtype": "api_retry", "retry_delay_ms": 2000,
                    "error_status": 529, "error": "overloaded" })
            );
            std::thread::sleep(Duration::from_secs(2));
            mcp.call("move", json!({ "move": "e2e4" }));
            std::thread::sleep(Duration::from_secs(60));
        }
        "retries" => {
            println!(
                "{}",
                json!({ "type": "system", "subtype": "api_retry", "attempt": 1, "max_retries": 10,
                    "retry_delay_ms": 512, "error_status": 429, "error": "rate_limit" })
            );
            mcp.call("move", json!({ "move": "e2e4" }));
            std::thread::sleep(Duration::from_secs(60));
        }
        "talks" => say("I resign."),
        "fails" => {
            println!(
                "{}",
                json!({ "type": "result", "is_error": true, "result": "Not logged in" })
            );
            std::process::exit(1);
        }
        "crashes" => {
            eprintln!("unknown option");
            std::process::exit(2);
        }
        "floods" => {
            let noise = [b'x'; 64 * 1024];
            while std::io::stdout().write_all(&noise).is_ok() {}
        }
        "complains" => {
            for _ in 0..64 {
                eprint!("{}", "x".repeat(64 * 1024));
            }
            mcp.call("move", json!({ "move": "e2e4" }));
            std::thread::sleep(Duration::from_secs(60));
        }
        "probes" => {
            let status = |answer: String| answer.lines().next().unwrap().to_owned();
            let play = json!({ "id": 1, "method": "tools/call", "params": { "name": "move", "arguments": { "move": "e2e4" } } });
            say(&status(mcp.send("POST", "Bearer guess", &play)));
            say(&status(mcp.send("GET", &mcp.secret, &json!({}))));
            let note = json!({ "method": "notifications/initialized" });
            say(&status(mcp.send("POST", &mcp.secret, &note)));
            say(&mcp.request("server/discover", json!({})));
        }
        other => panic!("unknown mode {other}"),
    }
}
