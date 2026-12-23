fn main() {
    // Tauri needs the folder to exist even when only checking or testing the crate.
    let _ = std::fs::create_dir_all("../dist");
    tauri_build::build();
}
