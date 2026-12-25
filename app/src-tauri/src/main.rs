#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activity;
mod config;
mod external;
mod human;
mod library;
mod named;
mod session;
mod storage;
mod tournament;
mod variants;

use std::time::Duration;

use tauri::{Manager, RunEvent};

use crate::activity::Activity;
use crate::external::External;
use crate::session::{Humans, Pause};

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Activity::default())
        .manage(External::default())
        .manage(Humans::default())
        .manage(tournament::Answers::default())
        .manage(Pause::default())
        .invoke_handler(tauri::generate_handler![
            config::pick_program,
            external::external_agent,
            session::check_variant,
            session::notation,
            session::start_match,
            session::resume_match,
            session::play_move,
            session::resign,
            session::retry_turn,
            session::stop_match,
            variants::piece_reach,
            variants::list_variants,
            variants::read_variant,
            variants::save_variant,
            variants::delete_variant,
            tournament::start_tournament,
            tournament::continue_tournament,
            tournament::retry_tournament,
            tournament::forfeit_match,
            tournament::list_tournaments,
            tournament::open_tournament,
            tournament::tournament_match,
            library::list_matches,
            library::open_match,
            library::delete_match,
        ])
        .setup(|app| {
            external::start_again(app.handle());
            Ok(())
        })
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
