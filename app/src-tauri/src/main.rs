#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod human;
mod session;

use std::time::Duration;

use tauri::{Manager, RunEvent};

use crate::session::Sessions;

fn main() {
    let app = tauri::Builder::default()
        .manage(Sessions::default())
        .invoke_handler(tauri::generate_handler![
            session::check_variant,
            session::start_match,
            session::play_move,
            session::resign,
            session::stop_match,
        ])
        .build(tauri::generate_context!())
        .expect("the app cannot start");
    app.run(|app, event| {
        if let RunEvent::ExitRequested { .. } = event
            && let Some(done) = app.state::<Sessions>().stop()
        {
            tauri::async_runtime::block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(3), done).await;
            });
        }
    });
}
