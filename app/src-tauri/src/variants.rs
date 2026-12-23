use std::io::Write;
use std::path::{Path, PathBuf};

use benchss_rules::{RuleSet, RuleSetError};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Manager};

/// No Betza step from d4 lands on or crosses h1 or a8, so the two kings a position needs change nothing.
const REACH_FEN: &str = "k7/8/8/8/3A4/8/8/7K w - - 0 1";

#[derive(Debug, PartialEq, Serialize)]
pub struct SavedVariant {
    name: String,
    /// Why the file cannot be used, if it cannot.
    error: Option<String>,
}

/// The squares a white piece reaches from d4 on an empty board.
#[tauri::command]
pub fn piece_reach(betza: String) -> Result<Vec<String>, String> {
    let piece = json!({ "letter": "a", "name": "a", "betza": betza });
    let variant = json!({ "name": "reach", "pieces": [piece], "start_fen": REACH_FEN });
    let rules = RuleSet::from_json(&variant.to_string()).map_err(|error| match error {
        RuleSetError::Betza { source, .. } => source.to_string(),
        other => other.to_string(),
    })?;
    let moves = rules.start().legal_moves();
    let from_d4 = moves.iter().filter(|mv| mv.from.to_string() == "d4");
    Ok(from_d4.map(|mv| mv.to.to_string()).collect())
}

#[tauri::command]
pub fn list_variants(app: AppHandle) -> Result<Vec<SavedVariant>, String> {
    list(&folder(&app)?)
}

#[tauri::command]
pub fn read_variant(app: AppHandle, name: String) -> Result<String, String> {
    read(&folder(&app)?, &name)
}

/// Saves a variant and returns its path, or `None` if it exists and `overwrite` is false.
#[tauri::command]
pub fn save_variant(
    app: AppHandle,
    json: String,
    overwrite: bool,
) -> Result<Option<PathBuf>, String> {
    save(&folder(&app)?, &json, overwrite)
}

#[tauri::command]
pub fn delete_variant(app: AppHandle, name: String) -> Result<(), String> {
    let path = file(&folder(&app)?, &name)?;
    std::fs::remove_file(path).map_err(|error| error.to_string())
}

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    let data = app.path().app_data_dir();
    Ok(data.map_err(|error| error.to_string())?.join("variants"))
}

fn file(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if name.is_empty() || !name.chars().all(plain) {
        return Err(format!(
            "{name:?} cannot be a file name: use only letters a-z, digits and hyphens"
        ));
    }
    let upper = name.to_ascii_uppercase();
    let port = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"));
    let numbered = port.is_some_and(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit());
    if numbered || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return Err(format!("{name:?} is a name reserved by Windows"));
    }
    Ok(folder.join(format!("{name}.json")))
}

fn read(folder: &Path, name: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(file(folder, name)?).map_err(|error| error.to_string())?;
    let rules = RuleSet::from_json(&text).map_err(|error| error.to_string())?;
    Ok(rules.to_json())
}

fn list(folder: &Path) -> Result<Vec<SavedVariant>, String> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(|error| error.to_string())?,
    };
    let mut saved: Vec<SavedVariant> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_stem()?.to_str()?.to_owned();
            (file(folder, &name).ok()? == path).then(|| SavedVariant {
                error: read(folder, &name).err(),
                name,
            })
        })
        .collect();
    saved.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(saved)
}

fn save(folder: &Path, json: &str, overwrite: bool) -> Result<Option<PathBuf>, String> {
    let rules = RuleSet::from_json(json).map_err(|error| error.to_string())?;
    let path = file(folder, rules.name())?;
    if !overwrite && path.exists() {
        return Ok(None);
    }
    let draft = path.with_extension("tmp");
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::File::create(&draft))
        .and_then(|mut file| {
            file.write_all(rules.to_json().as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&draft, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&draft);
        return Err(error.to_string());
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(betza: &str) -> String {
        let mut squares = piece_reach(betza.into()).unwrap();
        squares.sort();
        squares.join(" ")
    }

    fn variant(name: &str, betza: &str) -> String {
        json!({
            "name": name,
            "pieces": [{ "letter": "a", "name": "Archer", "betza": betza }],
            "start_fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBAKBNR w KQkq - 0 1",
        })
        .to_string()
    }

    #[test]
    fn reach_is_that_of_an_empty_board() {
        assert_eq!(reach("W"), "c4 d3 d5 e4");
        assert_eq!(reach("fR"), "d5 d6 d7 d8");
        assert_eq!(reach("C"), "a3 a5 c1 c7 e1 e7 g3 g5");
        assert_eq!(reach("Z"), "a2 a6 b1 b7 f1 f7 g2 g6");
        assert_eq!(reach("NN"), "b3 b5 b8 c2 c6 e2 e6 f3 f5 f8 h2 h6");
        assert_eq!(reach("B"), "a1 a7 b2 b6 c3 c5 e3 e5 f2 f6 g1 g7 h8");
        assert_eq!(piece_reach("Q".into()).unwrap().len(), 27);
        assert_eq!(reach("mRcpR"), reach("R"));
        assert_eq!(reach("gRgB"), "");
        assert_eq!(piece_reach("".into()), Err("empty Betza string".to_owned()));
    }

    #[test]
    fn hostile_names_are_rejected() {
        let folder = Path::new("variants");
        for name in [
            "", ".", "..", "../x", "..\\x", "/etc/x", "C:\\x", "C:x", "a.b", "a b", "ñ", "x\0",
            "CON", "con", "nul", "Aux", "prn", "com1", "LPT9",
        ] {
            assert!(file(folder, name).is_err(), "{name:?}");
        }
        for name in ["console", "com10", "com", "my-variant-2"] {
            assert_eq!(file(folder, name), Ok(folder.join(format!("{name}.json"))));
        }
    }

    #[test]
    fn variants_are_saved_listed_and_replaced_only_on_request() {
        let folder = std::env::temp_dir().join(format!("benchss-variants-{}", std::process::id()));
        assert_eq!(list(&folder), Ok(Vec::new()));
        let path = save(&folder, &variant("archers", "BN"), false).unwrap();
        assert_eq!(path, Some(folder.join("archers.json")));
        assert_eq!(save(&folder, &variant("archers", "RN"), false), Ok(None));
        assert!(read(&folder, "archers").unwrap().contains("\"BN\""));
        assert!(
            save(&folder, &variant("archers", "RN"), true)
                .unwrap()
                .is_some()
        );
        assert!(read(&folder, "archers").unwrap().contains("\"RN\""));
        assert!(save(&folder, &variant("con", "BN"), true).is_err());
        assert!(save(&folder, &variant("bad", "?"), true).is_err());

        std::fs::write(folder.join("broken.json"), [0xff, 0x00]).unwrap();
        std::fs::write(folder.join("a b.json"), variant("x", "BN")).unwrap();
        std::fs::write(folder.join("notes.txt"), "").unwrap();
        let saved = list(&folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let names: Vec<&str> = saved.iter().map(|variant| variant.name.as_str()).collect();
        assert_eq!(names, ["archers", "broken"]);
        assert_eq!(saved[0].error, None);
        assert!(saved[1].error.is_some());
    }
}
