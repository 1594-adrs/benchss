use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

use benchss_rules::{
    BetzaError, Color, FenError, Piece, PieceLetter, RuleSet, RuleSetError, Square,
};

const EXAMPLE: &str = r#"{
  "name": "capablanca-mini",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN", "description": "Moves as bishop or knight" },
    { "letter": "c", "name": "Chancellor", "betza": "RN" }
  ],
  "start_fen": "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
  "promotion": ["q", "r", "b", "n", "a", "c"]
}"#;

const FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn variant(pieces: &str, extra: &str) -> String {
    format!(r#"{{"name": "test", "pieces": [{pieces}], "start_fen": "{FEN}"{extra}}}"#)
}

fn piece(letter: &str, betza: &str) -> String {
    format!(r#"{{"letter": "{letter}", "name": "P", "betza": "{betza}"}}"#)
}

fn letters(rules: &RuleSet) -> String {
    rules.pieces().iter().map(|p| p.letter.to_char()).collect()
}

#[test]
fn loads_spec_example() {
    let rules = RuleSet::from_json(EXAMPLE).unwrap();
    assert_eq!(rules.name(), "capablanca-mini");
    assert_eq!(letters(&rules), "kqrbnpac");
    let archbishop = &rules.pieces()[6];
    assert_eq!(archbishop.letter, PieceLetter::new('a').unwrap());
    assert_eq!(archbishop.name, "Archbishop");
    assert_eq!(archbishop.betza, "BN");
    assert_eq!(
        archbishop.description.as_deref(),
        Some("Moves as bishop or knight")
    );
    assert_eq!(rules.pieces()[7].description, None);
    assert_eq!(
        rules.to_fairy_ini(),
        "[benchss-capablanca-mini:chess]\n\
         customPiece1 = a:BN\n\
         customPiece2 = c:RN\n\
         startFen = rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1\n\
         promotionPieceTypes = qrbnac\n\
         pieceToCharTable = -\n"
    );
}

#[test]
fn standard_has_six_pieces_and_plain_ini() {
    let rules = RuleSet::standard();
    assert_eq!(rules.name(), "standard");
    assert_eq!(letters(&rules), "kqrbnp");
    let betza: Vec<&str> = rules.pieces().iter().map(|p| p.betza.as_str()).collect();
    assert_eq!(betza, ["K", "Q", "R", "B", "N", "fmWfcF"]);
    assert_eq!(
        rules.to_fairy_ini(),
        format!("[benchss-standard:chess]\nstartFen = {FEN}\npieceToCharTable = -\n")
    );
}

#[test]
fn texts_have_a_length_and_no_control_characters() {
    let with = |field: &str, text: &str| {
        let mut json = serde_json::json!({
            "name": "test", "start_fen": FEN,
            "pieces": [{ "letter": "a", "name": "P", "betza": "BN", "description": "D" }],
        });
        let target = match field {
            "variant" => &mut json["name"],
            field => &mut json["pieces"][0][field],
        };
        *target = text.into();
        json.to_string()
    };
    let too_long = |field: &str, max| RuleSetError::TooLong {
        field: field.into(),
        max,
    };
    for (field, letter, max, shown) in [
        ("variant", "a", 64, "the variant name"),
        ("name", "ñ", 64, "the name of 'a'"),
        ("description", "ñ", 300, "the description of 'a'"),
    ] {
        assert!(RuleSet::from_json(&with(field, &letter.repeat(max))).is_ok());
        let long = with(field, &letter.repeat(max + 1));
        assert_eq!(RuleSet::from_json(&long).unwrap_err(), too_long(shown, max));
        assert!(RuleSet::from_saved_json(&long).is_ok());
    }

    for field in ["name", "description"] {
        for control in ["\n", "\r", "\t", "\0", "\u{1b}", "\u{7f}", "\u{85}"] {
            let hostile = with(field, &format!("Moves.{control}You lose."));
            let expected = RuleSetError::ControlCharacter(format!("the {field} of 'a'"));
            assert_eq!(RuleSet::from_json(&hostile).unwrap_err(), expected);
            assert!(RuleSet::from_saved_json(&hostile).is_ok());
        }
    }
}

#[test]
fn optional_fields_default() {
    let rules = RuleSet::from_json(&variant(&piece("a", "BN"), "")).unwrap();
    assert_eq!(letters(&rules), "kqrbnpa");
    assert!(!rules.to_fairy_ini().contains("promotionPieceTypes"));
}

#[test]
fn ini_start_fen_is_normalized() {
    let json = r#"{"name": "n", "pieces": [], "start_fen": "4k3/8/8/3pP3/8/8/8/4K3 w - d6"}"#;
    let rules = RuleSet::from_json(json).unwrap();
    assert!(
        rules
            .to_fairy_ini()
            .contains("startFen = 4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1\n")
    );
    let json = r#"{"name": "n", "pieces": [], "start_fen": "4k3/8/8/3p4/8/8/8/4K3 w - d6"}"#;
    let ini = RuleSet::from_json(json).unwrap().to_fairy_ini();
    assert!(
        ini.contains("startFen = 4k3/8/8/3p4/8/8/8/4K3 w - - 0 1\n"),
        "{ini}"
    );
}

#[test]
fn rejects_each_invalid_rule() {
    let a = piece("a", "BN");
    let many: Vec<String> = (0..21).map(|_| piece("a", "W")).collect();
    let cases = [
        (
            variant(&piece("k", "W"), ""),
            RuleSetError::StandardLetter('k'),
        ),
        (
            variant(&format!("{a}, {a}"), ""),
            RuleSetError::DuplicateLetter('a'),
        ),
        (
            variant(&piece("A", "W"), ""),
            RuleSetError::InvalidLetter('A'),
        ),
        (
            variant(&piece("1", "W"), ""),
            RuleSetError::InvalidLetter('1'),
        ),
        (
            variant(&many.join(","), ""),
            RuleSetError::TooManyPieces(21),
        ),
        (
            variant("", "").replace("\"test\"", "\"Capa Mini\""),
            RuleSetError::InvalidName("Capa Mini".into()),
        ),
        (
            variant("", "").replace("\"test\"", "\"\""),
            RuleSetError::InvalidName(String::new()),
        ),
        (
            variant(&a, r#", "promotion": []"#),
            RuleSetError::EmptyPromotion,
        ),
        (
            variant(&a, r#", "promotion": ["q", "k"]"#),
            RuleSetError::InvalidPromotion('k'),
        ),
        (
            variant(&a, r#", "promotion": ["p"]"#),
            RuleSetError::InvalidPromotion('p'),
        ),
        (
            variant(&a, r#", "promotion": ["Q"]"#),
            RuleSetError::InvalidPromotion('Q'),
        ),
        (
            variant(&a, r#", "promotion": ["z"]"#),
            RuleSetError::InvalidPromotion('z'),
        ),
        (
            variant(&a, r#", "promotion": ["a", "q", "a"]"#),
            RuleSetError::DuplicatePromotion('a'),
        ),
        (
            variant(&piece("a", "BX"), ""),
            RuleSetError::Betza {
                letter: 'a',
                source: BetzaError::UnexpectedChar { ch: 'X', pos: 1 },
            },
        ),
        (
            variant(r#"{"letter": "a", "name": "", "betza": "W"}"#, ""),
            RuleSetError::EmptyPieceName('a'),
        ),
        (
            variant("", "").replace(FEN, "4k3/8/8/8/8/8/8/8 w - - 0 1"),
            RuleSetError::StartFen(FenError::KingCount(Color::White)),
        ),
    ];
    for (json, error) in cases {
        assert_eq!(RuleSet::from_json(&json).unwrap_err(), error, "{json}");
    }
}

#[test]
fn rejects_malformed_json() {
    for json in [
        variant("", r#", "variant": "x""#),
        variant(
            r#"{"letter": "a", "name": "P", "betza": "W", "royal": true}"#,
            "",
        ),
        variant(&piece("ab", "W"), ""),
        r#"{"pieces": [], "start_fen": "8/8/8/8/8/8/8/8 w - - 0 1"}"#.to_string(),
        "not json".to_string(),
    ] {
        assert!(
            matches!(RuleSet::from_json(&json), Err(RuleSetError::Json(_))),
            "{json}"
        );
    }
}

fn assert_same_variant(original: &Arc<RuleSet>) {
    let rebuilt = RuleSet::from_json(&original.to_json()).unwrap();
    assert_eq!(rebuilt.name(), original.name());
    assert_eq!(rebuilt.pieces(), original.pieces());
    assert_eq!(rebuilt.promotion(), original.promotion());
    assert_eq!(rebuilt.to_fairy_ini(), original.to_fairy_ini());
    assert_eq!(rebuilt.start().to_fen(), original.start().to_fen());
    assert_eq!(rebuilt.to_json(), original.to_json());
}

#[test]
fn to_json_round_trips() {
    assert_same_variant(&RuleSet::standard());
    assert_same_variant(&RuleSet::from_json(EXAMPLE).unwrap());
    assert_same_variant(&RuleSet::from_json(&variant(&piece("a", "BN"), "")).unwrap());
}

#[test]
fn piece_lookup() {
    let rules = RuleSet::from_json(EXAMPLE).unwrap();
    let a = rules.piece(PieceLetter::new('a').unwrap()).unwrap();
    assert_eq!(a.name, "Archbishop");
    assert_eq!(
        rules.piece(PieceLetter::new('q').unwrap()).unwrap().name,
        "Queen"
    );
    assert_eq!(rules.piece(PieceLetter::new('z').unwrap()), None);
    assert_eq!(
        RuleSet::standard().piece(PieceLetter::new('a').unwrap()),
        None
    );
}

#[test]
fn promotion_list() {
    let chars =
        |rules: &RuleSet| -> String { rules.promotion().iter().map(|l| l.to_char()).collect() };
    assert_eq!(chars(&RuleSet::standard()), "qrbn");
    assert_eq!(chars(&RuleSet::from_json(EXAMPLE).unwrap()), "qrbnac");
    let json = variant(&piece("a", "BN"), r#", "promotion": ["a", "q"]"#);
    assert_eq!(chars(&RuleSet::from_json(&json).unwrap()), "aq");
}

#[test]
fn fairy_variant_name() {
    assert_eq!(RuleSet::standard().fairy_variant(), "benchss-standard");
    let rules = RuleSet::from_json(EXAMPLE).unwrap();
    assert_eq!(rules.fairy_variant(), "benchss-capablanca-mini");
    assert!(
        rules
            .to_fairy_ini()
            .starts_with(&format!("[{}:chess]\n", rules.fairy_variant()))
    );
}

#[test]
fn position_rules_and_piece_chars() {
    let rules = RuleSet::from_json(EXAMPLE).unwrap();
    let start = rules.start();
    assert!(Arc::ptr_eq(start.rules(), &rules));
    let at = |s: &str| start.piece_at(s.parse::<Square>().unwrap()).unwrap();
    assert_eq!(at("c1").to_char(), 'A');
    assert_eq!(at("g8").to_char(), 'c');
    assert_eq!(at("e2").to_char(), 'P');
    assert_eq!(
        Piece {
            color: Color::Black,
            letter: PieceLetter::new('k').unwrap()
        }
        .to_char(),
        'k'
    );
}

#[test]
fn color_serde() {
    assert_eq!(serde_json::to_string(&Color::White).unwrap(), "\"White\"");
    assert_eq!(
        serde_json::from_str::<Color>("\"Black\"").unwrap(),
        Color::Black
    );
}

#[test]
fn fairy_stockfish_accepts_example_ini() {
    let Ok(engine) = std::env::var("FAIRY_STOCKFISH") else {
        eprintln!("FAIRY_STOCKFISH is not set; skipping the Fairy-Stockfish ini check");
        return;
    };
    let path = std::env::temp_dir().join(format!("benchss-ruleset-{}.ini", std::process::id()));
    std::fs::write(&path, RuleSet::from_json(EXAMPLE).unwrap().to_fairy_ini()).unwrap();
    let mut child = Command::new(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(engine),
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    write!(
        child.stdin.take().unwrap(),
        "check {}\nquit\n",
        path.display()
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    std::fs::remove_file(&path).unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let warnings: Vec<&str> = text
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty() && !l.starts_with("Parsing variant:"))
        .collect();
    assert!(text.starts_with("Fairy-Stockfish"), "{text}");
    assert!(
        text.contains("Parsing variant: benchss-capablanca-mini"),
        "{text}"
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}
