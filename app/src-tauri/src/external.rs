use std::path::{Path, PathBuf};
use std::time::Duration;

use benchss_harness_players::ExternalServer;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::sync::Mutex;

use crate::activity::Activity;
use crate::tournament::write;

const PORT: u16 = 47615;
/// An agent that waits for its turn calls at least every 45 seconds.
const CONNECTED: Duration = Duration::from_secs(60);

/// The server that the user's own agent connects to, once it has been asked for.
#[derive(Default)]
pub struct External(Mutex<Option<ExternalServer>>);

/// What the agent has in its configuration, so it stays the same between runs of the app.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct Settings {
    port: u16,
    token: String,
}

#[derive(Serialize)]
pub struct Connection {
    url: String,
    port: u16,
    token: String,
    /// Whether the agent has called in the last minute.
    connected: bool,
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    let folder = app.path().app_data_dir();
    Ok(folder
        .map_err(|error| error.to_string())?
        .join("external-agent.json"))
}

fn read(path: &Path) -> Result<Settings, String> {
    if let Ok(bytes) = std::fs::read(path)
        && let Ok(settings) = serde_json::from_slice(&bytes)
    {
        return Ok(settings);
    }
    let mut secret = [0; 16];
    getrandom::fill(&mut secret).map_err(|error| error.to_string())?;
    let token = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(Settings { port: PORT, token })
}

/// The running server, started if needed.
async fn open(
    running: &mut Option<ExternalServer>,
    path: &Path,
    port: Option<u16>,
) -> Result<(ExternalServer, Settings), String> {
    let mut settings = read(path)?;
    let port = port.unwrap_or(settings.port);
    if let Some(server) = running
        && port == settings.port
    {
        return Ok((server.clone(), settings));
    }
    settings.port = port;
    let server = ExternalServer::start(settings.port, settings.token.clone()).await;
    let server = server.map_err(|error| {
        format!(
            "Port {} cannot be used: {error}. Choose another under Options and limits per turn.",
            settings.port
        )
    })?;
    write(path, &settings).map_err(|error| error.to_string())?;
    *running = Some(server.clone());
    Ok((server, settings))
}

pub async fn server(app: &AppHandle) -> Result<ExternalServer, String> {
    let external = app.state::<External>();
    let mut running = external.0.lock().await;
    Ok(open(&mut running, &file(app)?, None).await?.0)
}

/// Starts the server with the app if an agent was ever connected, so that it finds it.
pub fn start_again(app: &AppHandle) {
    if file(app).is_ok_and(|path| path.exists()) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { server(&app).await.map(drop) });
    }
}

/// How to connect an agent, and whether one is there. A new `port` moves the server.
#[tauri::command]
pub async fn external_agent(
    app: AppHandle,
    external: State<'_, External>,
    activity: State<'_, Activity>,
    port: Option<u16>,
) -> Result<Connection, String> {
    if port.is_some() {
        activity.check_idle()?;
    }
    let mut running = external.0.lock().await;
    let (server, Settings { port, token }) = open(&mut running, &file(&app)?, port).await?;
    Ok(Connection {
        url: server.url().to_owned(),
        port,
        token,
        connected: server.last_call().is_some_and(|ago| ago < CONNECTED),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn keeps_its_port_and_token() {
        let folder = std::env::temp_dir().join(format!("benchss-external-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("external-agent.json");
        let first = read(&path).unwrap();
        assert_eq!((first.port, first.token.len()), (PORT, 32));
        assert_ne!(first.token, read(&path).unwrap().token);

        let free = || {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let mut running = None;
        let chosen = free();
        let (server, settings) = open(&mut running, &path, Some(chosen)).await.unwrap();
        assert_eq!(server.url(), format!("http://127.0.0.1:{chosen}/mcp"));
        assert_eq!(read(&path).unwrap(), settings);

        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = taken.local_addr().unwrap().port();
        let error = open(&mut running, &path, Some(busy)).await.err().unwrap();
        assert!(
            error.starts_with(&format!("Port {busy} cannot be used")),
            "{error}"
        );
        assert_eq!(read(&path).unwrap(), settings);
        assert_eq!(running.unwrap().url(), server.url());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
