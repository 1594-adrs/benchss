use std::sync::Arc;

use benchss_rules::{Move, Position, RuleSet, perft};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq -";
const POS3: &str = "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1";
const POS4: &str = "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1";
const POS4_MIRROR: &str = "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1";
const POS5: &str = "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8";
const POS6: &str = "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10";

const CAPABLANCA_MINI: &str = r#"{
  "name": "capablanca-mini",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN", "description": "Moves as bishop or knight" },
    { "letter": "c", "name": "Chancellor", "betza": "RN" }
  ],
  "start_fen": "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
  "promotion": ["q", "r", "b", "n", "a", "c"]
}"#;

fn standard(fen: &str, depth: u32) -> u64 {
    perft(
        &Position::from_fen(&RuleSet::standard(), fen).unwrap(),
        depth,
    )
}

#[test]
fn start_depth_5() {
    assert_eq!(standard(START, 5), 4_865_609);
}

#[test]
fn kiwipete_depth_4() {
    assert_eq!(standard(KIWIPETE, 4), 4_085_603);
}

#[test]
fn position_3_depth_5() {
    assert_eq!(standard(POS3, 5), 674_624);
}

#[test]
fn position_4_and_mirror_depth_4() {
    assert_eq!(standard(POS4, 4), 422_333);
    assert_eq!(standard(POS4_MIRROR, 4), 422_333);
}

#[test]
fn position_5_depth_4() {
    assert_eq!(standard(POS5, 4), 2_103_487);
}

#[test]
fn position_6_depth_4() {
    assert_eq!(standard(POS6, 4), 3_894_594);
}

#[test]
#[ignore]
fn start_depth_6() {
    assert_eq!(standard(START, 6), 119_060_324);
}

#[test]
#[ignore]
fn kiwipete_depth_5() {
    assert_eq!(standard(KIWIPETE, 5), 193_690_690);
}

#[test]
#[ignore]
fn position_3_depth_6() {
    assert_eq!(standard(POS3, 6), 11_030_083);
}

#[test]
#[ignore]
fn position_4_and_mirror_depth_5() {
    assert_eq!(standard(POS4, 5), 15_833_292);
    assert_eq!(standard(POS4_MIRROR, 5), 15_833_292);
}

#[test]
#[ignore]
fn position_5_depth_5() {
    assert_eq!(standard(POS5, 5), 89_941_194);
}

#[test]
#[ignore]
fn position_6_depth_5() {
    assert_eq!(standard(POS6, 5), 164_075_551);
}

#[test]
fn spec_example_variant_depth_3() {
    let rules = RuleSet::from_json(CAPABLANCA_MINI).unwrap();
    assert_eq!(perft(&rules.start(), 3), 12_439);
}

#[test]
fn castling_past_a_lame_dabbaba() {
    let json = r#"{"name": "lame", "pieces": [{"letter": "x", "name": "Lame dabbaba", "betza": "nD"}],
        "start_fen": "4k3/8/8/8/8/8/8/R3K3 w Q - 0 1"}"#;
    let rules: Arc<RuleSet> = RuleSet::from_json(json).unwrap();
    let pos = Position::from_fen(&rules, "4k3/8/8/8/8/8/8/R3Kx2 w Q - 0 1").unwrap();
    let moves = pos.legal_moves();
    assert_eq!(perft(&pos, 1), 15);
    assert!(moves.contains(&"e1c1".parse::<Move>().unwrap()));
    assert!(!moves.contains(&"e1d1".parse::<Move>().unwrap()));
}

fn targets_from_d4(betza: &str, fen: &str) -> Vec<String> {
    let json = format!(
        r#"{{"name": "probe", "pieces": [{{"letter": "x", "name": "X", "betza": "{betza}"}}], "start_fen": "{fen}"}}"#
    );
    let pos = RuleSet::from_json(&json).unwrap().start();
    let mut targets: Vec<String> = pos
        .legal_moves()
        .iter()
        .filter(|m| m.from.to_string() == "d4")
        .map(|m| m.to.to_string())
        .collect();
    targets.sort();
    targets
}

#[test]
fn hoppers_ranges_and_modalities_match_reference_probe() {
    let cases = [
        ("pR", "1k6/8/3P4/8/3X4/8/7K/8 w - - 0 1", "d7 d8"),
        ("mpR", "1k1r4/8/3P4/8/3X4/8/7K/8 w - - 0 1", "d7"),
        ("cpR", "1k1r4/8/3P4/8/3X4/8/7K/8 w - - 0 1", "d8"),
        ("gR", "1k6/3p4/3P4/8/3X4/8/7K/8 w - - 0 1", "d7"),
        ("gB", "1k6/6p1/8/4P3/3X4/8/7K/8 w - - 0 1", "f6"),
        ("gRgB", "1k6/8/3P4/8/3X4/8/7K/8 w - - 0 1", "d7"),
        (
            "W3",
            "1k6/8/3p4/8/3X4/8/7K/8 w - - 0 1",
            "a4 b4 c4 d1 d2 d3 d5 d6 e4 f4 g4",
        ),
        (
            "mRcpR",
            "1k6/8/3p4/3P4/3X4/8/7K/8 w - - 0 1",
            "a4 b4 c4 d1 d2 d3 d6 e4 f4 g4 h4",
        ),
    ];
    for (betza, fen, expected) in cases {
        let expected: Vec<String> = expected.split(' ').map(String::from).collect();
        assert_eq!(targets_from_d4(betza, fen), expected, "{betza} {fen}");
    }
}

#[test]
fn reports_check() {
    let rules = RuleSet::standard();
    assert!(!rules.start().is_check());
    let checked = Position::from_fen(&rules, "4k3/8/8/8/8/8/8/4R1K1 b - - 0 1").unwrap();
    assert!(checked.is_check());
}
