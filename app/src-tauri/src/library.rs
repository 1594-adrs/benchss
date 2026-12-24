use std::path::{Path, PathBuf};

use benchss_arena::{Event, MatchRecord, MatchResult, RecordError};
use serde::Serialize;
use tauri::{AppHandle, Manager};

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

pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    let data = app.path().app_data_dir();
    Ok(data.map_err(|error| error.to_string())?.join("matches"))
}

#[tauri::command(async)]
pub fn list_matches(app: AppHandle) -> Result<Vec<Saved>, String> {
    list(&folder(&app)?)
}

#[tauri::command(async)]
pub fn open_match(app: AppHandle, file: String) -> Result<MatchRecord, String> {
    read(&folder(&app)?, &file)
}

/// The record of a match that was stopped or cut off, the only kinds that can go on.
pub fn unfinished(folder: &Path, file: &str) -> Result<MatchRecord, String> {
    let record = read(folder, file)?;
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

fn read(folder: &Path, file: &str) -> Result<MatchRecord, String> {
    digits(file).ok_or("This is not the name of a saved match.")?;
    let unreadable = |error: String| format!("{file} cannot be read: {error}");
    let bytes = std::fs::read(folder.join(file)).map_err(|error| unreadable(error.to_string()))?;
    let record: MatchRecord =
        serde_json::from_slice(&bytes).map_err(|error| unreadable(error.to_string()))?;
    match record.events.first() {
        Some(Event::Started { .. }) => Ok(record),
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
            summary: read(folder, &file).ok().and_then(|record| summary(&record)),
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
            assert_eq!(error, "This is not the name of a saved match.", "{file}");
        }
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
