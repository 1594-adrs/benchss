use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager};

/// The path of a file or folder of the app's data.
pub fn data(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let folder = app.path().app_data_dir();
    Ok(folder.map_err(|error| error.to_string())?.join(name))
}

/// Replaces the file in one step, so that closing the app never leaves half of it.
pub fn write(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    let content = serde_json::to_vec(value)?;
    let written = std::fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(&content)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let folder = std::env::temp_dir().join(format!("benchss-storage-{}", std::process::id()));
        let taken = folder.join("1.json");
        std::fs::create_dir_all(taken.join("full")).unwrap();
        assert!(write(&taken, &1).is_err());
        assert!(!folder.join("1.tmp").exists());
        let free = folder.join("2.json");
        write(&free, &1).unwrap();
        write(&free, &2).unwrap();
        assert_eq!(std::fs::read_to_string(&free).unwrap(), "2");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
