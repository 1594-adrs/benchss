use std::path::{Path, PathBuf};

use benchss_arena::{Event, MatchRecord, MatchResult, RecordError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};

/// A match as its file keeps it. A `MatchRecord` reads it too.
#[derive(Debug, Deserialize, Serialize)]
pub struct SavedMatch {
    pub events: Vec<Event>,
    /// The `SeatConfig` of `white` and `black`, to offer the same players when it goes on. Not
    /// typed, so that a configuration this version does not know leaves the match readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seats: Option<Value>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Saved {
    file: String,
    /// `None` if the file cannot be read.
    summary: Option<Summary>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Summary {
    white: String,
    black: String,
    variant: String,
    result: Option<MatchResult>,
    plies: usize,
}

const NOT_A_MATCH: &str = "This is not the name of a saved match.";

pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    let data = app.path().app_data_dir();
    Ok(data.map_err(|error| error.to_string())?.join("matches"))
}

#[tauri::command(async)]
pub fn list_matches(app: AppHandle) -> Result<Vec<Saved>, String> {
    list(&folder(&app)?)
}

#[tauri::command(async)]
pub fn open_match(app: AppHandle, file: String) -> Result<SavedMatch, String> {
    read(&folder(&app)?, &file)
}

#[tauri::command(async)]
pub fn delete_match(app: AppHandle, file: String) -> Result<(), String> {
    delete(&folder(&app)?, &file)
}

fn delete(folder: &Path, file: &str) -> Result<(), String> {
    digits(file).ok_or(NOT_A_MATCH)?;
    std::fs::remove_file(folder.join(file))
        .map_err(|error| format!("{file} cannot be deleted: {error}"))
}

/// The record of a match that was stopped or cut off, the only kinds that can go on.
pub fn unfinished(folder: &Path, file: &str) -> Result<MatchRecord, String> {
    let events = read(folder, file)?.events;
    let record = MatchRecord { events };
    match record.result() {
        None | Some(MatchResult::Stopped) => Ok(record),
        _ => Err(RecordError::Finished.to_string()),
    }
}

/// The digits of `<digits>.json`, the only file names the window may ask for.
fn digits(file: &str) -> Option<&str> {
    let digits = file.strip_suffix(".json")?;
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(digits)
}

fn read(folder: &Path, file: &str) -> Result<SavedMatch, String> {
    digits(file).ok_or(NOT_A_MATCH)?;
    let unreadable = |error: String| format!("{file} cannot be read: {error}");
    let bytes = std::fs::read(folder.join(file)).map_err(|error| unreadable(error.to_string()))?;
    let saved: SavedMatch =
        serde_json::from_slice(&bytes).map_err(|error| unreadable(error.to_string()))?;
    match saved.events.first() {
        Some(Event::Started { .. }) => Ok(saved),
        _ => Err(unreadable(RecordError::NoStart.to_string())),
    }
}

fn list(folder: &Path) -> Result<Vec<Saved>, String> {
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let entries = std::fs::read_dir(folder).map_err(|error| error.to_string())?;
    let mut files: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|file| digits(file).is_some())
        .collect();
    files.sort_by_key(|file| {
        std::cmp::Reverse(digits(file).and_then(|name| name.parse::<u64>().ok()))
    });
    Ok(files
        .into_iter()
        .map(|file| Saved {
            summary: read(folder, &file).ok().and_then(|saved| {
                let events = saved.events;
                summary(&MatchRecord { events })
            }),
            file,
        })
        .collect())
}

fn summary(record: &MatchRecord) -> Option<Summary> {
    let variant = record.events.iter().find_map(|event| match event {
        Event::Started { variant, .. } => Some(variant.clone()),
        _ => None,
    })?;
    let (white, black) = record.events.iter().rev().find_map(|event| match event {
        Event::Started { white, black, .. } | Event::Resumed { white, black } => {
            Some((white.clone(), black.clone()))
        }
        _ => None,
    })?;
    let moved = |event: &&Event| matches!(event, Event::Moved { .. });
    Some(Summary {
        white,
        black,
        variant,
        result: record.result().cloned(),
        plies: record.events.iter().filter(moved).count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: &str = r#"{"Started":{"variant":"standard","variant_json":"{}","start_fen":"","white":"A","black":"B"}}"#;
    const MOVED: &str = r#"{"Moved":{"color":"White","mv":"e2e4","fen":""}}"#;
    const STOPPED: &str = r#"{"Ended":{"result":"Stopped"}}"#;

    fn folder_with(name: &str, files: &[(&str, String)]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("benchss-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (file, content) in files {
            std::fs::write(folder.join(file), content).unwrap();
        }
        folder
    }

    fn record(events: &[&str]) -> String {
        format!(r#"{{"events":[{}]}}"#, events.join(","))
    }

    #[test]
    fn hostile_file_names_are_rejected() {
        let folder = folder_with("names", &[("1.json", record(&[STARTED]))]);
        let absolute = folder.join("1.json").display().to_string();
        assert!(read(&folder, "1.json").is_ok());
        for file in [
            "",
            ".",
            "..",
            ".json",
            "../1.json",
            "..\\1.json",
            "./1.json",
            "/1.json",
            "C:1.json",
            "CON",
            "CON.json",
            "NUL.json",
            "1",
            "1.JSON",
            "1.json ",
            "1.json.",
            "1.json::$DATA",
            "-1.json",
            "1 .json",
            "1.json\0",
            "\u{0661}.json",
            &absolute,
        ] {
            let error = read(&folder, file).unwrap_err();
            assert_eq!(error, NOT_A_MATCH, "{file}");
            assert_eq!(delete(&folder, file).unwrap_err(), NOT_A_MATCH, "{file}");
        }
        assert_eq!(delete(&folder, "1.json"), Ok(()));
        assert!(!folder.join("1.json").exists());
        assert!(delete(&folder, "1.json").is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_corrupt_file_does_not_break_the_list() {
        let resumed = r#"{"Resumed":{"white":"C","black":"D"}}"#;
        let files = [
            ("9.json", record(&[STARTED, MOVED, resumed, STOPPED])),
            ("10.json", "{\"events\":[".to_owned()),
            ("11.json", record(&[])),
            ("12.json", record(&[STARTED])),
            ("notes.json", String::new()),
        ];
        let folder = folder_with("list", &files);
        std::fs::create_dir_all(folder.join("13.json")).unwrap();
        let saved = list(&folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let names: Vec<_> = saved.iter().map(|saved| saved.file.as_str()).collect();
        assert_eq!(
            names,
            ["13.json", "12.json", "11.json", "10.json", "9.json"]
        );
        let readable: Vec<_> = saved.iter().map(|saved| saved.summary.is_some()).collect();
        assert_eq!(readable, [false, true, false, false, true]);
        let expected = Summary {
            white: "C".into(),
            black: "D".into(),
            variant: "standard".into(),
            result: Some(MatchResult::Stopped),
            plies: 1,
        };
        assert_eq!(saved[4].summary, Some(expected));
        assert_eq!(list(&folder), Ok(Vec::new()));
    }

    #[test]
    fn only_unfinished_matches_can_go_on() {
        let draw = r#"{"Ended":{"result":{"Rules":{"outcome":"stalemate","winner":null}}}}"#;
        let files = [
            ("1.json", record(&[STARTED, STOPPED])),
            ("2.json", record(&[STARTED, draw])),
            ("3.json", record(&[STARTED])),
        ];
        let folder = folder_with("stopped", &files);
        assert!(unfinished(&folder, "1.json").is_ok());
        assert!(unfinished(&folder, "2.json").is_err());
        assert!(unfinished(&folder, "3.json").is_ok());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
