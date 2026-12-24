//! A scripted UCI engine for tests: its file name picks what it does.

use std::io::{BufRead, Write};

fn main() {
    let path = std::env::current_exe().unwrap();
    let mode = path.file_stem().unwrap().to_string_lossy().into_owned();
    if mode == "exits" {
        return;
    }
    let mut position = String::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        match line.split(' ').next().unwrap() {
            "uci" if mode != "silent" => {
                println!("noise\nid name Fake {mode}\noption name Skill Level type spin default 1");
                if mode == "loads-nothing" {
                    println!("option name VariantPath type string");
                    println!("option name UCI_Variant type combo");
                }
                println!("uciok");
            }
            "isready" => println!("readyok"),
            "position" => position = line,
            "go" => match mode.as_str() {
                "none" => println!("bestmove (none)"),
                "garbage" => println!("bestmove hello"),
                "illegal" => println!("bestmove e2e5"),
                "dies" => return,
                "floods" => {
                    let noise = [b'x'; 4096];
                    while std::io::stdout().write_all(&noise).is_ok() {}
                    return;
                }
                "dies-once" if !path.with_extension("died").exists() => {
                    std::fs::write(path.with_extension("died"), "").unwrap();
                    return;
                }
                "thinks" => println!("info depth 1 score cp 0"),
                _ => {
                    let played = position.split(" moves ").nth(1).unwrap_or("");
                    let moves = ["e2e4", "e7e5", "g1f3", "(none)"];
                    let ply = played.split_whitespace().count();
                    println!("info depth 1 score cp 1 string old");
                    println!("info depth 2 score cp 2 string {position} | {line}");
                    println!("info string no result here");
                    println!("bestmove {} ponder a1a1", moves[ply.min(3)]);
                }
            },
            _ => {}
        }
    }
}
