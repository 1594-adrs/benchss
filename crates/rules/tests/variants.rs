use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use benchss_rules::{RuleSet, perft};

const OPEN_WHITE: &str = "r3k2r/1pp2ppp/p1n1x3/3pP3/2P1X1b1/2N2N2/PP3PPP/R3K2R w KQkq d6 0 1";
const OPEN_BLACK: &str = "r3k2r/pp3ppp/2n2n2/2p1x3/3pX3/2P1N3/PP3PPP/R3K2R b KQkq - 0 1";

const BETZA_ROWS: &[&str] = &[
    "W", "F", "D", "N", "A", "H", "C", "Z", "G", "R", "B", "Q", "K", "WW", "FF", "NN", "W3", "R2",
    "N2", "mR", "cR", "mRcB", "mNcK", "fW", "bW", "lW", "rW", "sW", "vW", "ffW", "flW", "brW",
    "fF", "bF", "lF", "rF", "flF", "frF", "blF", "brF", "fsF", "fN", "bN", "lN", "rN", "sN", "vN",
    "ffN", "bbN", "llN", "rrN", "flN", "frN", "blN", "brN", "fsN", "pR", "pB", "gR", "gB", "pRpB",
    "gRgB", "mRcpR", "nN", "nA", "nZ", "nD", "W2D", "RD", "bK", "bQ", "bR", "bbF", "bbW", "blW",
    "brG", "bsB", "bsF", "bsN", "bsW", "bsZ", "fC", "fK", "fQ", "ffC", "ffF", "flA", "flB", "flC",
    "flD", "flR", "frW", "frZ", "fsH", "fsR", "fsW", "lC", "lK", "lQ", "llF", "llW", "rK", "rQ",
    "rrF", "rrW", "sF", "sK", "sQ", "sR", "ssF", "ssN", "ssW", "vB", "vF", "vK", "vQ", "vZ", "vvF",
    "vvN", "vvW",
];

const MULTI_TERM: &[&str] = &[
    "fR3bB2",
    "fsNbW2",
    "W2D",
    "RD",
    "BA",
    "cfRmbB",
    "mfWcfF",
    "fnN",
    "fpR",
    "cpB",
    "mgR",
    "fNN",
    "lWW",
    "mRcpR",
    "mfpRcbR",
    "fRlpR",
    "vRspR",
    "fpRlgR",
    "RpB",
    "BgR",
    "pRgB",
    "fRbnD",
    "fBbnA",
    "RnD",
    "BnA",
    "mfRcbnD",
    "bpRbnD",
    "pRnD",
    "sgRsnD",
    "vpRfnDbnD",
    "mNNcN",
    "nNpR",
    "NNnZ",
    "fWbpR",
    "fDbpR",
    "fRbW3",
];

const MIXED: &[(char, &str)] = &[
    ('a', "BN"),
    ('c', "mRcpR"),
    ('h', "nN"),
    ('g', "gRgB"),
    ('e', "lNrF"),
];

struct Case {
    label: String,
    pieces: Vec<(char, String)>,
    promotion: Option<&'static str>,
    fen: &'static str,
    depth: u32,
}

fn case(label: &str, betza: &str, promotion: Option<&'static str>, fen: &'static str) -> Case {
    Case {
        label: label.to_string(),
        pieces: vec![('x', betza.to_string())],
        promotion,
        fen,
        depth: 3,
    }
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for betza in BETZA_ROWS {
        for (side, fen) in [("white", OPEN_WHITE), ("black", OPEN_BLACK)] {
            cases.push(case(&format!("{betza} {side} to move"), betza, None, fen));
        }
    }
    for betza in MULTI_TERM {
        for (side, fen) in [("white", OPEN_WHITE), ("black", OPEN_BLACK)] {
            cases.push(case(&format!("{betza} {side} to move"), betza, None, fen));
        }
    }
    let interactions: &[(&str, &str, Option<&'static str>, &'static str)] = &[
        (
            "castling past a lame dabbaba",
            "nD",
            None,
            "4k3/8/8/8/8/8/8/R3Kx2 w Q - 0 1",
        ),
        (
            "camel attacks both castling transits",
            "C",
            None,
            "r3k2r/8/8/8/4x3/8/8/R3K2R w KQkq - 0 1",
        ),
        (
            "camel checks a castling king",
            "C",
            None,
            "r3k2r/8/8/8/5x2/8/3PPP2/R3K2R w KQkq - 0 1",
        ),
        (
            "promotion to a new piece",
            "NN",
            Some("xq"),
            "1n2k3/P6P/8/8/8/8/p6p/1N2K3 w - - 0 1",
        ),
        (
            "no promotion to an unlisted piece",
            "NN",
            None,
            "1n2k3/P6P/8/8/8/8/p6p/1N2K3 w - - 0 1",
        ),
        (
            "en passant pinned by a sideways rook",
            "sR",
            None,
            "8/8/8/K2pP2x/8/8/8/7k w - d6 0 1",
        ),
        (
            "en passant pinned by a right rook",
            "rR",
            None,
            "8/8/8/K2pP2x/8/8/8/7k w - d6 0 1",
        ),
        (
            "en passant not pinned by a left rook",
            "lR",
            None,
            "8/8/8/K2pP2x/8/8/8/7k w - d6 0 1",
        ),
        (
            "new piece about to give double check",
            "NC",
            None,
            "4k3/8/8/8/4X3/8/8/4R1K1 w - - 0 1",
        ),
        (
            "new piece in double check",
            "NC",
            None,
            "4k3/8/3X4/8/8/8/8/4R1K1 b - - 0 1",
        ),
        (
            "black new piece checks",
            "C",
            None,
            "4k3/8/8/8/5x2/8/3PPP2/4K3 w - - 0 1",
        ),
        (
            "cannon checks through a screen",
            "pR",
            None,
            "4k3/8/2n5/8/4p3/8/8/4X1K1 b - - 0 1",
        ),
        (
            "cannon makes interposing illegal",
            "pR",
            None,
            "4k3/8/2n5/8/8/8/8/4X1K1 b - - 0 1",
        ),
        (
            "cannon pins the second screen",
            "pR",
            None,
            "4k3/4n3/8/8/4P3/8/8/4X1K1 b - - 0 1",
        ),
        (
            "xiangqi cannon pins the second screen",
            "mRcpR",
            None,
            "4k3/4n3/8/8/4P3/8/8/4X1K1 b - - 0 1",
        ),
        (
            "grasshopper checks over a hurdle",
            "gRgB",
            None,
            "4k3/4p3/2n5/8/8/8/8/4X1K1 b - - 0 1",
        ),
    ];
    for &(label, betza, promotion, fen) in interactions {
        cases.push(case(label, betza, promotion, fen));
    }
    cases.push(Case {
        label: "spec example from the start".to_string(),
        pieces: vec![('a', "BN".to_string()), ('c', "RN".to_string())],
        promotion: Some("qrbnac"),
        fen: "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
        depth: 3,
    });
    cases.push(Case {
        label: "five new pieces in an open middlegame".to_string(),
        pieces: MIXED.iter().map(|&(l, b)| (l, b.to_string())).collect(),
        promotion: None,
        fen: "r2gk2r/pp1h1ppp/2c1ea2/3pp3/3PP3/2C1EA2/PP1H1PPP/R2GK2R w KQkq - 0 1",
        depth: 3,
    });
    cases
}

fn json(name: &str, case: &Case) -> String {
    let pieces: Vec<String> = case
        .pieces
        .iter()
        .map(|(letter, betza)| {
            format!(r#"{{"letter": "{letter}", "name": "P", "betza": "{betza}"}}"#)
        })
        .collect();
    let promotion = case.promotion.map_or(String::new(), |p| {
        let letters: Vec<String> = p.chars().map(|c| format!(r#""{c}""#)).collect();
        format!(r#", "promotion": [{}]"#, letters.join(", "))
    });
    format!(
        r#"{{"name": "{name}", "pieces": [{}], "start_fen": "{}"{promotion}}}"#,
        pieces.join(", "),
        case.fen
    )
}

fn engine_output(engine: &Path, ini: &str, name: &str, fen: &str, depth: u32) -> String {
    let path = std::env::temp_dir().join(format!(
        "benchss-variants-{}-{name}.ini",
        std::process::id()
    ));
    std::fs::write(&path, ini).unwrap();
    let mut child = Command::new(engine)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(
        child.stdin.take().unwrap(),
        "check {ini}\nload {ini}\nsetoption name UCI_Variant value benchss-{name}\nposition fen {fen}\ngo perft {depth}\nquit\n",
        ini = path.display()
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    std::fs::remove_file(&path).unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
}

fn engine_path() -> Option<PathBuf> {
    let engine = std::env::var("FAIRY_STOCKFISH").ok()?;
    Some(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(engine),
    )
}

fn compare(engine: &Path, i: usize, case: &Case) -> Option<String> {
    let name = format!("case{i}");
    let rules =
        RuleSet::from_json(&json(&name, case)).unwrap_or_else(|e| panic!("{}: {e}", case.label));
    let pos = rules.start();
    let ours: BTreeMap<String, u64> = pos
        .legal_moves()
        .into_iter()
        .map(|mv| {
            (
                mv.to_string(),
                perft(&pos.play(mv).unwrap(), case.depth - 1),
            )
        })
        .collect();

    let text = engine_output(engine, &rules.to_fairy_ini(), &name, case.fen, case.depth);
    let loaded = format!("info string variant benchss-{name} ");
    let mut theirs = BTreeMap::new();
    let mut nodes = None;
    let mut unexpected = Vec::new();
    for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        if let Some(n) = line.strip_prefix("Nodes searched: ") {
            nodes = n.trim().parse::<u64>().ok();
        } else if let Some((mv, n)) = line.split_once(": ")
            && !mv.contains(' ')
            && let Ok(n) = n.trim().parse::<u64>()
        {
            theirs.insert(mv.to_string(), n);
        } else if !line.starts_with("Parsing variant:") && !line.starts_with(&loaded) {
            unexpected.push(line.to_string());
        }
    }
    assert!(
        text.starts_with("Fairy-Stockfish"),
        "{}: {text}",
        case.label
    );
    assert!(
        text.contains(&loaded),
        "{}: variant not loaded
{text}",
        case.label
    );
    assert!(
        unexpected.is_empty(),
        "{}: engine warnings {unexpected:?}",
        case.label
    );

    let total: u64 = ours.values().sum();
    if nodes == Some(total) && ours == theirs {
        return None;
    }
    let moves: BTreeSet<&String> = ours.keys().chain(theirs.keys()).collect();
    let differing: Vec<String> = moves
        .into_iter()
        .filter(|mv| ours.get(*mv) != theirs.get(*mv))
        .map(|mv| format!("{mv}: ours {:?} engine {:?}", ours.get(mv), theirs.get(mv)))
        .collect();
    Some(format!(
        "{} ({}, depth {}): ours {total}, engine {nodes:?}; {differing:?}",
        case.label, case.fen, case.depth
    ))
}

#[test]
fn perft_divide_matches_fairy_stockfish() {
    let Some(engine) = engine_path() else {
        eprintln!(
            "FAIRY_STOCKFISH is not set; skipping the differential perft against Fairy-Stockfish"
        );
        return;
    };
    let cases = cases();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let failures: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|w| {
                let (engine, cases) = (&engine, &cases);
                scope.spawn(move || {
                    (w..cases.len())
                        .step_by(workers)
                        .filter_map(|i| compare(engine, i, &cases[i]))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    eprintln!("{} differential cases against Fairy-Stockfish", cases.len());
    assert!(
        failures.is_empty(),
        "{}",
        failures.join(
            "
"
        )
    );
}
