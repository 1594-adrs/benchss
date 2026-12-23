#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activity;
mod config;
mod human;
mod session;
mod variants;

use std::time::Duration;

use tauri::{Manager, RunEvent};

use crate::activity::Activity;
use crate::session::Humans;

fn main() {
    let app = tauri::Builder::default()
        .manage(Activity::default())
        .manage(Humans::default())
        .invoke_handler(tauri::generate_handler![
            session::check_variant,
            session::start_match,
            session::play_move,
            session::resign,
            session::stop_match,
            variants::piece_reach,
            variants::list_variants,
            variants::read_variant,
            variants::save_variant,
            variants::delete_variant,
        ])
        .build(tauri::generate_context!())
        .expect("the app cannot start");
    app.run(|app, event| {
        if let RunEvent::ExitRequested { .. } = event
            && let Some(done) = app.state::<Activity>().close()
        {
            tauri::async_runtime::block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(3), done).await;
            });
        }
    });
}
